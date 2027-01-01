//! Editor request lifecycle. Match each event to its window and request.
use super::{
    Answer, Buffer, Command, Editor, Key, Page, Replay, Running, StreamCompletion, Submission,
    TextEdit, Tx,
};

impl Editor {
    pub(super) fn can_send(&self) -> bool {
        self.running.is_none()
            && !self.composing()
            && !self.input.text.trim().is_empty()
            && self.input.text.chars().count() <= 32000
            && aura_runtime::desktop::validate_language_pair(&self.from, &self.to).is_ok()
    }
    pub(super) fn submit(&mut self, replay: Option<Replay>) {
        if self.running.is_some() || self.composing() {
            return;
        }
        if replay.is_none() && (!matches!(self.page, Page::Edit) || !self.can_send()) {
            return;
        }
        if replay.is_none()
            && let Some(e) = &self.loaded
            && self.input.text == e.source_text
        {
            self.page = Page::Replay(Replay {
                entry: e.clone(),
                original: false,
            });
            return;
        }
        let approved = self.choice().route.clone();
        let mut draft = self.draft();
        let mut model = approved.model.clone();
        if let Some(r) = &replay {
            if self.dirty()
                || !matches!(&self.page, Page::Replay(p) if p.entry == r.entry && p.original == r.original)
            {
                return;
            }
            draft.text = r.entry.source_text.clone();
            if r.original {
                draft.source = r.entry.source_lang.clone();
                draft.target = r.entry.target_lang.clone();
                draft.profile = r
                    .entry
                    .profile_id
                    .clone()
                    .unwrap_or_else(|| aura_runtime::profiles::DEFAULT_PROFILE_ID.into());
                if let Some(i) = self
                    .seed
                    .choices
                    .iter()
                    .position(|c| c.route.active_profile_id == draft.profile)
                {
                    self.profile = i
                }
                model = r.entry.model.clone();
            }
            if self.input.text != draft.text {
                self.input = TextEdit::new(&draft.text);
            }
            self.loaded = Some(r.entry.clone());
            self.baseline.clone_from(&draft.text);
            self.from = draft.source.clone();
            self.to = draft.target.clone();
            self.page = Page::Edit;
            self.history.clear();
        }
        self.next_id += 1;
        let key = Key {
            window: self.epoch,
            request: self.next_id,
        };
        let Ok((registration, signal)) = self.registry.register(key.request) else {
            return;
        };
        self.running = Some(Running {
            key,
            draft: draft.clone(),
            text: String::new(),
            retry: None,
            model,
        });
        self.feedback = None;
        self.notice("", false);
        self.post(Command::Submit(Submission {
            key,
            registration,
            signal,
            draft,
            approved,
            replay,
        }));
    }
    pub(super) fn cancel(&mut self) {
        if let Some(r) = self.running.take() {
            self.registry.cancel(r.key.request);
            self.post(Command::Cancel(r.key));
        }
    }
    pub fn chunk(&mut self, key: Key, buf: Buffer) {
        let delta = std::mem::take(&mut *buf.lock().unwrap());
        if let Some(r) = self.running.as_mut().filter(|r| r.key == key) {
            r.retry = None;
            r.text.push_str(&delta)
        }
    }
    pub fn retry(&mut self, key: Key, n: u8) {
        if let Some(r) = self.running.as_mut().filter(|r| r.key == key) {
            r.retry = Some(n)
        }
    }
    pub fn complete(
        &mut self,
        key: Key,
        target: String,
        result: Result<StreamCompletion, String>,
        warning: bool,
        tx: &mut Tx,
    ) {
        let Some(r) = self.running.take_if(|r| r.key == key) else {
            return;
        };
        match result {
            Ok(done) if !done.cancelled => {
                self.baseline = r.draft.text.clone();
                self.answer = Some(Answer {
                    draft: r.draft,
                    text: done.translated_text,
                    target,
                    model: r.model,
                    usage: done.usage,
                });
                if warning {
                    self.notice("历史未保存", true)
                }
                tx.announce(self.tr("翻译完成"), rune::LiveRegion::Polite);
            }
            Ok(_) => self.notice("本次翻译已被取消或替换。", false),
            Err(reason) => {
                self.notice(reason, true);
                tx.announce(self.tr("翻译失败"), rune::LiveRegion::Polite);
            }
        }
    }
}
