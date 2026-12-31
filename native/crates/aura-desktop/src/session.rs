//! One writer owns pending and visible selections. All replies, including UI
//! clicks, carry the generation that produced them.
use crate::{
    mock::Chunk,
    selection::{Target, Ticket},
    shared::{CursorAnchor, fingerprint},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(test)]
mod race;

pub const LOADING_DELAY: Duration = Duration::from_millis(160);

#[derive(Clone)]
pub struct Panel {
    pub token: u64,
    pub source: Arc<str>,
    pub output: String,
    pub error: Option<String>,
    pub retry: Option<u8>,
    pub warning: bool,
    pub pinned: bool,
    pub done: bool,
    pub anchor: CursorAnchor,
}

struct Active {
    ticket: Ticket,
    panel: Panel,
    started: Instant,
    visible: bool,
}

enum Pending {
    Reading(u64, Target),
    Offered(Ticket),
    Confirming(Ticket),
}

#[derive(Default)]
pub struct Session {
    next: u64,
    pending: Option<Pending>,
    current: Option<Active>,
}

impl Session {
    pub fn begin(&mut self, target: Target) -> u64 {
        self.dismiss(false);
        self.next += 1;
        self.pending = Some(Pending::Reading(self.next, target));
        self.next
    }

    pub fn offer(&mut self, id: u64, value: Option<&str>) -> Option<CursorAnchor> {
        if !matches!(&self.pending,Some(Pending::Reading(expected,_)) if *expected==id) {
            return None;
        }
        let Pending::Reading(_, target) = self.pending.take()? else {
            return None;
        };
        let point = target.point;
        self.pending = Some(Pending::Offered(Ticket {
            id,
            target,
            fingerprint: fingerprint(value?),
        }));
        Some(point)
    }

    pub fn accept(&mut self, id: u64) -> Option<Target> {
        if !matches!(&self.pending,Some(Pending::Offered(t)) if t.id==id) {
            return None;
        }
        let Pending::Offered(ticket) = self.pending.take()? else {
            return None;
        };
        let target = ticket.target.clone();
        self.pending = Some(Pending::Confirming(ticket));
        Some(target)
    }

    pub fn confirm(&mut self, id: u64, value: Option<String>, now: Instant) -> bool {
        if !matches!(&self.pending,Some(Pending::Confirming(t)) if t.id==id) {
            return false;
        }
        let Some(Pending::Confirming(ticket)) = self.pending.take() else {
            return false;
        };
        let Some(text) = value.filter(|s| fingerprint(s) == ticket.fingerprint) else {
            return false;
        };
        let kept = self.current.as_ref().filter(|j| j.panel.pinned);
        let panel = Panel {
            token: id,
            source: text.into(),
            output: String::new(),
            error: None,
            retry: None,
            warning: false,
            done: false,
            pinned: kept.is_some(),
            anchor: kept.map_or(ticket.target.point, |j| j.panel.anchor),
        };
        self.current = Some(Active {
            ticket,
            panel,
            started: now,
            visible: false,
        });
        true
    }

    pub fn panel(&self) -> Option<&Panel> {
        self.current.as_ref().map(|a| &a.panel)
    }
    pub fn target(&self) -> Option<&Target> {
        self.current.as_ref().map(|a| &a.ticket.target)
    }

    pub fn loading(&mut self, now: Instant) -> Option<Panel> {
        let current = self.current.as_mut()?;
        if current.visible || now.saturating_duration_since(current.started) < LOADING_DELAY {
            return None;
        }
        current.visible = true;
        Some(current.panel.clone())
    }

    pub fn chunk(&mut self, part: Chunk) -> Option<Panel> {
        let active = self.current.as_mut()?;
        let p = &mut active.panel;
        if part.token != p.token
            || p.done
            || part.prefix.len() <= p.output.len()
            || !part.prefix.starts_with(&p.output)
        {
            return None;
        }
        p.output = part.prefix.to_owned();
        p.done = part.done;
        active.visible = true;
        Some(p.clone())
    }

    pub fn pin(&mut self, id: u64) -> Option<Panel> {
        let p = &mut self.current.as_mut()?.panel;
        if p.token != id || !p.done && !p.pinned {
            return None;
        }
        p.pinned = !p.pinned;
        Some(p.clone())
    }

    pub fn update(&mut self, id: u64, change: impl FnOnce(&mut Panel)) -> Option<Panel> {
        let a = self.current.as_mut()?;
        if a.panel.token != id || a.panel.done || a.panel.error.is_some() {
            return None;
        }
        change(&mut a.panel);
        a.visible = true;
        Some(a.panel.clone())
    }
    pub fn copy(&self, id: u64) -> Option<&str> {
        self.panel()
            .filter(|p| p.token == id && p.done)
            .map(|p| p.output.as_str())
    }

    pub fn close(&mut self, id: u64) -> bool {
        if self.panel().is_some_and(|p| p.token == id) {
            if matches!(self.pending, Some(Pending::Confirming(_))) {
                self.pending = None;
            }
            self.current = None;
            true
        } else {
            false
        }
    }

    pub fn dismiss(&mut self, force: bool) {
        self.pending = None;
        if force || !self.panel().is_some_and(|p| p.pinned) {
            self.current = None;
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn monitored(&self) -> Option<&Ticket> {
        match &self.pending {
            Some(Pending::Offered(ticket)) => Some(ticket),
            Some(_) => None,
            None => self
                .current
                .as_ref()
                .filter(|a| !a.panel.pinned)
                .map(|a| &a.ticket),
        }
    }

    pub fn still_valid(&self, id: u64, sample: Option<&str>) -> bool {
        self.monitored()
            .is_none_or(|t| t.id != id || sample.is_some_and(|s| fingerprint(s) == t.fingerprint))
    }
}
