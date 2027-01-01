//! Draft transitions shared by compact input and the development editor.
//! Only a successful reply for this window can resume a deferred action.
use super::{Answer, Command, Draft, Editor, Next, Page, TextEdit, Tx};

impl Editor {
    pub fn request_exit(&mut self, tx: &mut Tx) {
        self.request(Next::Quit, tx)
    }

    pub(super) fn editing_blocked(&self) -> bool {
        self.composing() || self.submitting || matches!(self.page, Page::Saving(..))
    }

    pub(super) fn request(&mut self, action: Next, tx: &mut Tx) {
        if self.editing_blocked() {
            return;
        }
        if let Next::Replay(r) = &action
            && (self.running.is_some()
                || !matches!(&self.page, Page::Replay(p) if p.entry == r.entry && p.original == r.original))
        {
            return;
        }
        if self.dirty() {
            self.page = Page::Unsaved(action);
            tx.focus("cancel-dialog", true)
        } else {
            self.proceed(action, tx)
        }
    }

    pub(super) fn proceed(&mut self, action: Next, tx: &mut Tx) {
        self.cancel();
        self.page = Page::Edit;
        self.notice("", false);
        match action {
            Next::Close => {
                self.capture_placement();
                tx.close_window();
                return;
            }
            Next::Quit => {
                self.capture_placement();
                self.post(Command::Quit);
                return;
            }
            Next::New => {
                self.input = TextEdit::default();
                self.baseline.clear();
                self.answer = None;
                self.loaded = None;
            }
            Next::Restore(d) => self.restore(d),
            Next::Replay(replay) => {
                self.page = Page::Replay(replay.clone());
                self.submit(Some(replay));
            }
            Next::Load(entry) => {
                self.restore(Draft {
                    text: entry.source_text.clone(),
                    source: entry.source_lang.clone(),
                    target: entry.target_lang.clone(),
                    profile: entry.profile_id.clone().unwrap_or_else(|| "default".into()),
                });
                self.answer = Some(Answer {
                    draft: self.draft(),
                    text: entry.translated_text.clone(),
                    target: entry.target_lang.clone(),
                    model: entry.model.clone(),
                    usage: entry.usage.clone(),
                });
                self.loaded = Some(entry);
                if !self.error {
                    self.notice("已载入历史，未发送。", false)
                }
            }
        }
        tx.focus("source", false);
    }

    pub(super) fn restore(&mut self, d: Draft) {
        self.input = TextEdit::new(&d.text);
        self.baseline = d.text;
        if self.compact {
            self.use_active_profile();
            return;
        }
        self.from = d.source;
        self.to = d.target;
        self.answer = None;
        self.loaded = None;
        if let Some(i) = self
            .seed
            .choices
            .iter()
            .position(|p| p.route.active_profile_id == d.profile)
        {
            self.profile = i
        } else {
            self.notice("方案已移除", true)
        }
    }

    pub(super) fn save(&mut self, keep: bool, next: Option<Next>) {
        if self.editing_blocked()
            || keep && self.input.text.is_empty()
            || self.running.is_some() && next.is_none()
        {
            return;
        }
        if keep && (self.input.text.chars().count() > 32000 || self.input.text.contains('\0')) {
            self.page = Page::Edit;
            self.notice("请检查原文长度。", true);
            return;
        }
        let d = keep.then(|| self.draft());
        self.page = Page::Saving(d.clone(), next);
        self.post(Command::Save(self.epoch, d));
    }

    pub fn saved(&mut self, epoch: u64, result: Result<(), String>, tx: &mut Tx) {
        if epoch != self.epoch || !matches!(self.page, Page::Saving(..)) {
            return;
        }
        let Page::Saving(d, next) = std::mem::replace(&mut self.page, Page::Edit) else {
            return;
        };
        if let Err(msg) = result {
            self.notice(msg, true);
            self.focus_input(tx);
            return;
        }
        if let Some(d) = &d {
            self.baseline.clone_from(&d.text);
        }
        self.flash(
            if d.is_none() {
                "已删除草稿"
            } else if self.seed.allow_save {
                "草稿已保存"
            } else {
                "草稿仅保留到退出"
            },
            tx,
        );
        self.seed.saved = Ok(d);
        self.notice("", false);
        if let Some(action) = next {
            self.proceed(action, tx)
        } else {
            tx.focus("source", false)
        }
    }
}
