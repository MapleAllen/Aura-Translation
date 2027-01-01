//! One writer owns pending and visible selections. All replies, including UI
//! clicks, carry the generation that produced them.
use crate::{
    mock::Chunk,
    selection::{Target, Ticket},
    shared::{CursorAnchor, fingerprint},
};
use std::time::{Duration, Instant};

#[cfg(test)]
mod race;

pub const LOADING_DELAY: Duration = Duration::from_millis(160);

#[derive(Clone)]
pub struct Panel {
    pub token: u64,
    pub manual: bool,
    pub output: String,
    pub error: Option<String>,
    pub retry: Option<u8>,
    pub warning: bool,
    pub pinned: bool,
    pub done: bool,
    pub anchor: CursorAnchor,
}

struct Active {
    // Only automatic translations have a source to recheck. The original
    // text never travels to the result overlay, including its accessibility tree.
    ticket: Option<Ticket>,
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

    pub fn confirm(&mut self, id: u64, value: Option<&str>, now: Instant) -> bool {
        if !matches!(&self.pending,Some(Pending::Confirming(t)) if t.id==id) {
            return false;
        }
        let Some(Pending::Confirming(ticket)) = self.pending.take() else {
            return false;
        };
        if !value.is_some_and(|s| fingerprint(s) == ticket.fingerprint) {
            return false;
        }
        let kept = self.current.as_ref().filter(|j| j.panel.pinned);
        let anchor = kept.map_or(ticket.target.point, |j| j.panel.anchor);
        self.activate(Some(ticket), anchor, kept.is_some(), now);
        true
    }

    pub fn manual(&mut self, anchor: CursorAnchor) -> u64 {
        self.dismiss(true);
        self.next += 1;
        self.activate(None, anchor, false, Instant::now());
        self.next
    }
    fn activate(
        &mut self,
        ticket: Option<Ticket>,
        anchor: CursorAnchor,
        pinned: bool,
        now: Instant,
    ) {
        let manual = ticket.is_none();
        self.current = Some(Active {
            ticket,
            panel: Panel {
                token: self.next,
                manual,
                output: String::new(),
                error: None,
                retry: None,
                warning: false,
                done: false,
                pinned,
                anchor,
            },
            started: now,
            visible: manual,
        });
    }

    pub fn panel(&self) -> Option<&Panel> {
        self.current.as_ref().map(|a| &a.panel)
    }
    pub fn target(&self) -> Option<&Target> {
        self.current.as_ref()?.ticket.as_ref().map(|t| &t.target)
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
                .and_then(|a| a.ticket.as_ref()),
        }
    }

    pub fn still_valid(&self, id: u64, sample: Option<&str>) -> bool {
        self.monitored()
            .is_none_or(|t| t.id != id || sample.is_some_and(|s| fingerprint(s) == t.fingerprint))
    }
}
