//! Manual input and history replay share destination and draft validation.
use super::{Job, Revision, Service, Sink};
use crate::{
    Event,
    editor::{self, Command, HistoryAction, Key, Submission},
};
use aura_runtime::{
    ReplayDestination, desktop,
    editor::Draft,
    translate::{Intent, StreamCompletion},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};

impl Service {
    pub fn manual(
        &mut self,
        id: u64,
        draft: Draft,
        approved: &ReplayDestination,
        send: Sender<Event>,
    ) -> Result<(), String> {
        if approved.active_profile_id != self.config.active_profile_id
            || draft.source != self.config.source_lang
            || draft.target != self.config.target_lang
        {
            return Err("记录或配置已变更，请取消后重试。".into());
        }
        let intent = self.editor_intent(draft, approved, None)?;
        self.cancel();
        self.start_panel(id, intent, send, || true)
    }
    pub fn editor_seed(&self, restore: bool) -> editor::Seed {
        let persistent = restore && self.version.is_some();
        let allow_save = persistent && self.config.desktop.records(false);
        editor::Seed {
            choices: self.choices(),
            active: self.config.active_profile_id.clone(),
            placement: (persistent && !crate::PACKAGED)
                .then(aura_runtime::editor::load_placement)
                .flatten(),
            pinned: self.config.window_pinned,
            saved: if allow_save {
                aura_runtime::editor::load_draft().map_err(|_| ())
            } else {
                Ok(None)
            },
            allow_save,
            records: self.config.desktop.records(false),
        }
    }
    pub fn choices(&self) -> Vec<editor::Choice> {
        let mut choices = vec![];
        let mut c = self.config.clone();
        for profile in &self.profiles.profiles {
            if crate::PACKAGED && profile.id != self.config.active_profile_id {
                continue;
            }
            profile.apply_to_config(&mut c);
            choices.push(editor::Choice::new(&c, profile.name.clone()));
        }
        choices
    }

    pub fn editor_save(&self, draft: Option<&aura_runtime::editor::Draft>) -> Result<(), String> {
        if !self.current() {
            return Err("记录或配置已变更，请取消后重试。".into());
        }
        if self.version.is_some() && self.config.desktop.records(false) {
            aura_runtime::editor::save_draft(draft)
                .map_err(|_| "无法保存此草稿，请检查长度或敏感信息。".to_owned())?;
        }
        Ok(())
    }
    pub fn editor_place(&self, p: &aura_runtime::editor::Placement) {
        if self.version.is_some() && self.current() {
            let _ = aura_runtime::editor::save_placement(p);
        }
    }
    pub fn editor_history(&mut self, action: HistoryAction) -> Result<Vec<editor::Entry>, String> {
        if !self.current() {
            return Err("记录或配置已变更，请取消后重试。".into());
        }
        self.refresh_history();
        let Some(h) = self.history.as_mut() else {
            return Ok(vec![]);
        };
        h.set_policy(&self.config.desktop)
            .map_err(|_| "无法加载近期翻译记录。")?;
        match action {
            HistoryAction::List => Ok(h.list()),
            HistoryAction::Delete(id) => h.delete(&id),
            HistoryAction::Clear => h.clear(),
        }
        .map(|entries| entries.into_iter().map(editor::preview).collect())
        .map_err(|_| "无法更新历史记录。".into())
    }
    pub(super) fn editor_intent(
        &self,
        mut draft: Draft,
        approved: &ReplayDestination,
        replay: Option<&editor::Replay>,
    ) -> Result<Intent, String> {
        if !self.current() {
            return Err("记录或配置已变更，请取消后重试。".into());
        }
        let mut config = self.config.clone();
        self.profiles
            .find(&approved.active_profile_id)
            .ok_or("方案已移除")?
            .apply_to_config(&mut config);
        approved.check(&config)?;
        if let Some(replay) = replay {
            let stored = self
                .history
                .as_ref()
                .and_then(|h| h.for_replay(&replay.entry.id))
                .ok_or("记录或配置已变更，请取消后重试。")?;
            if editor::preview(stored.clone()) != *replay.entry || stored.source_text != draft.text
            {
                return Err("记录或配置已变更，请取消后重试。".into());
            }
            if replay.original {
                if replay.entry.api_base_url.is_empty() {
                    return Err("服务地址无效".into());
                }
                aura_runtime::resolve_history_profile(&mut config, &stored, &self.profiles)?;
                draft.source = stored.source_lang;
                draft.target = stored.target_lang;
            }
        }
        if draft.profile != config.active_profile_id {
            return Err("重译目的地已更改，请重新确认".into());
        }
        desktop::validate_language_pair(&draft.source, &draft.target)?;
        if draft.text.trim().is_empty()
            || draft.text.chars().count() > 32000
            || draft.text.contains('\0')
        {
            return Err("请检查原文长度。".into());
        }
        self.authorize(&mut config)?;
        let target_lang = if draft.source == "auto" && draft.target == config.target_lang {
            desktop::choose_language(&draft.text, &draft.target, &config.recipe).to_owned()
        } else {
            draft.target
        };
        Ok(Intent {
            config,
            source_lang: draft.source,
            target_lang,
            text: draft.text,
            automatic: false,
        })
    }
    pub fn editor_start(
        &mut self,
        submission: Submission,
        send: Sender<Event>,
    ) -> Result<(), String> {
        let Submission {
            key,
            registration,
            signal,
            draft,
            approved,
            replay,
        } = submission;
        if self.editing.is_some() || registration.while_active(|| ()).is_none() {
            return Err("本次翻译已被取消或替换。".into());
        }
        if replay.is_some() {
            self.refresh_history();
        }
        let intent = self.editor_intent(draft, &approved, replay.as_ref());
        self.release_history();
        let intent = intent?;
        let live = Arc::new(AtomicBool::new(true));
        let allowed = live.clone();
        let version = self.version.clone();
        let target = intent.target_lang.clone();
        self.runtime.submit(
            signal,
            intent.clone(),
            Sink(send.clone(), Default::default(), Some(key)),
            move || {
                allowed.load(Ordering::Acquire) && version.as_ref().is_none_or(Revision::current)
            },
            move |result| {
                let _ = send.send(Command::Complete(key, target, result).into());
            },
        )?;
        self.editing = Some((
            key,
            Job {
                registration,
                intent,
                live,
            },
        ));
        Ok(())
    }

    pub fn editor_cancel(&mut self, key: Key) {
        self.editing.take_if(|(id, _)| *id == key);
    }
    pub fn stop_manual(&mut self) -> Option<Key> {
        self.editing.take().map(|(key, _)| key)
    }
    pub fn editor_finish(
        &mut self,
        key: Key,
        result: &Result<StreamCompletion, String>,
    ) -> Option<bool> {
        let (_, job) = self.editing.take_if(|(id, _)| *id == key)?;
        Some(self.record(job, result))
    }
}
