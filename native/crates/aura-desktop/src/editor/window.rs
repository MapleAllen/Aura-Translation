//! A closed window releases its native surface. Drafts live in Editor and
//! survive reopening; replies and history belong to one window epoch.
use super::{
    CloseResponse, Command, Editor, MIN, Next, Page, Placement, TextEdit, Tx, WindowHandle,
};

fn restore_placement(window: &WindowHandle, p: Placement) {
    let displays = rune::displays();
    let Some(d) = displays.iter().find(|d| {
        let ((x, y), (width, height)) = d.work_area();
        (x..x.saturating_add_unsigned(width)).contains(&p.x)
            && (y..y.saturating_add_unsigned(height)).contains(&p.y)
    }) else {
        return;
    };
    let ((x, y), (width, height)) = d.work_area();
    let scale = d.scale as f32;
    let size = (
        p.width.clamp(MIN.0, (width as f32 / scale).max(MIN.0)),
        p.height.clamp(MIN.1, (height as f32 / scale).max(MIN.1)),
    );
    let fit = |start: i32, extent: u32, pos: i32, size: f32| {
        let end = start.saturating_add_unsigned(extent);
        pos.min(end.saturating_sub((size * scale) as i32))
            .max(start)
    };
    window.set_position((fit(x, width, p.x, size.0), fit(y, height, p.y, size.1)));
    window.resize_instant(size);
}

impl Editor {
    pub(super) fn ready(&mut self, tx: &mut Tx) {
        if self.compact {
            self.focus_input(tx);
            return;
        }
        if let Some(window) = self.window.lock().unwrap().as_ref() {
            window.set_always_on_top(self.pinned);
            if let Some(p) = self.seed.placement {
                restore_placement(window, p);
            }
        }
        tx.focus("source", false);
        tx.instant();
    }

    pub(super) fn capture_placement(&mut self) {
        if self.compact {
            return;
        }
        let Some(p) = self
            .window
            .lock()
            .unwrap()
            .as_ref()
            .and_then(WindowHandle::placement)
        else {
            return;
        };
        let ((x, y), (w, h)) = p.restore.unwrap_or((p.position, p.content_size));
        if w == 0 || h == 0 || p.scale <= 0. {
            return;
        }
        let value = Placement {
            x,
            y,
            width: (f64::from(w) / p.scale) as f32,
            height: (f64::from(h) / p.scale) as f32,
            pinned: self.pinned,
        };
        self.seed.placement = Some(value);
        self.post(Command::Placement(value));
    }

    pub(super) fn pin(&mut self) {
        self.pinned = !self.pinned;
        if let Some(w) = self.window.lock().unwrap().as_ref() {
            w.set_always_on_top(self.pinned)
        }
        self.capture_placement();
    }

    pub(super) fn close_request(&mut self, tx: &mut Tx) -> CloseResponse {
        if self.editing_blocked() {
            return CloseResponse::Defer;
        }
        if self.compact {
            return CloseResponse::Close;
        }
        self.capture_placement();
        if self.dirty() {
            self.request(Next::Close, tx);
            CloseResponse::Defer
        } else {
            CloseResponse::Close
        }
    }

    pub(super) fn closed(&mut self, _: &mut Tx) {
        self.cancel();
        self.registry.close();
        self.registry = Default::default();
        self.epoch += 1;
        self.next_id = 0;
        self.page = Page::Edit;
        self.history = Vec::new();
        self.query = TextEdit::default();
        self.status_filter = None;
        self.pair_filter = None;
        self.history_revision += 1;
        self.loading = false;
        self.feedback = None;
        self.post(Command::Closed);
    }
}
