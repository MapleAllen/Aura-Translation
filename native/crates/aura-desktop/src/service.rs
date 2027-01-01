//! Business side of the native shell. The desktop worker serializes changes to
//! its settings, request registry and history. Rune receives display data only.
use crate::{
    Event, Options,
    editor::{self, Command, HistoryAction, Key, Submission},
    selection::{Purpose, Target, focused},
};
use aura_runtime::{
    ReplayDestination, Runtime, RuntimeScope,
    config::{AppConfig, Provider},
    desktop,
    editor::Draft,
    history::TranslationHistoryStore,
    profiles::TranslationProfilesStore,
    request::{CancellationRegistry, RegisteredTranslation},
    translate::{Intent, StreamCompletion, TranslationErrorPayload, TranslationEventSink},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};

pub type Buffer = Arc<Mutex<String>>;
struct Sink(Sender<Event>, Buffer, Option<Key>);
impl TranslationEventSink for Sink {
    fn emit_chunk(&mut self, id: u64, delta: String) {
        if delta.is_empty() {
            return;
        }
        let mut pending = self.1.lock().unwrap();
        let wake = pending.is_empty();
        pending.push_str(&delta);
        if wake {
            let _ = self.0.send(match self.2 {
                Some(key) => Command::Chunk(key, self.1.clone()).into(),
                None => Event::Delta(id, self.1.clone()),
            });
        }
    }
    fn emit_retry(&mut self, id: u64, attempt: u8) {
        let _ = self.0.send(match self.2 {
            Some(key) => Command::Retry(key, attempt).into(),
            None => Event::Retry(id, attempt),
        });
    }
    // The completion callback also handles preflight rejection and cancellation.
    fn emit_done(&mut self, _: u64) {}
    fn emit_error(&mut self, _: TranslationErrorPayload) {}
}

#[derive(Clone)]
struct Revision(Arc<Mutex<aura_runtime::scope::SettingsVersion>>);
impl Revision {
    fn new(v: aura_runtime::scope::SettingsVersion) -> Self {
        Self(Arc::new(Mutex::new(v)))
    }
    fn current(&self) -> bool {
        self.0.lock().unwrap().current()
    }
}

pub struct Service {
    pub scope: RuntimeScope,
    pub runtime: Runtime,
    pub config: AppConfig,
    profiles: TranslationProfilesStore,
    history: Option<TranslationHistoryStore>,
    requests: CancellationRegistry,
    active: Option<Job>,
    editing: Option<(Key, Job)>,
    version: Option<Revision>,
    remote: bool,
    stdio: bool,
}
struct Job {
    registration: RegisteredTranslation,
    intent: Intent,
    live: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
    }
}

impl Service {
    pub fn open(opts: &mut Options) -> Result<(Self, Option<crate::center::Book>), String> {
        #[cfg(feature = "standalone-package")]
        let scope = RuntimeScope::NativeStandalone;
        #[cfg(not(feature = "standalone-package"))]
        let scope = if cfg!(feature = "dsh-package") {
            RuntimeScope::NativeDshPreview
        } else if cfg!(feature = "dsh-companion") {
            RuntimeScope::NativeDshDev
        } else {
            RuntimeScope::NativeDev
        };
        let runtime = Runtime::start(scope)?;
        Self::load(opts, scope, runtime)
    }
    pub(crate) fn load(
        opts: &mut Options,
        scope: RuntimeScope,
        runtime: Runtime,
    ) -> Result<(Self, Option<crate::center::Book>), String> {
        let ephemeral =
            opts.port.is_some() || opts.prefs.mock || opts.fixture.is_some() || opts.sdk_idle;
        let mut book = None;
        let (config, mut profiles, version) = if ephemeral {
            let mut c = AppConfig::default();
            if !opts.editor && !opts.sdk_idle {
                c.desktop.selection = "icon".into();
            }
            c.desktop.history = "none".into();
            c.desktop.local_only = !(scope.host() && opts.fixture.is_some());
            if let Some(port) = opts.port {
                c.provider = Provider::Compatible;
                // No credential lookup, including pending-key markers.
                c.api_key_storage = aura_runtime::config::ApiKeyStorage::PlaintextFallback;
                c.api_base_url = format!("http://127.0.0.1:{port}/v1");
                c.model = "local".into();
            }
            (c, TranslationProfilesStore::default(), None)
        } else {
            let owner = crate::center::Book::management()?;
            let settings = owner.values();
            book = opts.managed().then_some(owner);
            settings
        };
        let mut config = config;
        // Enforce retention at startup without keeping a second copy of every
        // source and translation while the app is in the tray.
        if !ephemeral && !opts.manage && config.desktop.records(false) {
            let (mut store, _) = TranslationHistoryStore::load_with_issues();
            let _ = store.set_policy(&config.desktop);
        }
        let mut history = None;
        if opts.editor && !opts.input && opts.port.is_some() {
            config.desktop.history = "manual".into();
            history = Some(TranslationHistoryStore::in_memory());
        }
        if profiles.profiles.is_empty() {
            use aura_runtime::profiles::TranslationProfile;
            profiles.active_profile_id = config.active_profile_id.clone();
            profiles.profiles.push(TranslationProfile::from_config(
                &config.active_profile_id,
                if opts.port.is_some() {
                    "Loopback"
                } else {
                    "Aura"
                },
                &config,
            ));
            if opts.editor && !opts.input && opts.port.is_some() {
                let mut alternate = TranslationProfile::from_config("english", "English", &config);
                alternate.target_lang = "English".into();
                alternate.model = "local-en".into();
                profiles.profiles.push(alternate);
            }
        }
        if let Some(store) = &mut history {
            let _ = store.set_policy(&config.desktop);
        }
        let english = opts.prefs.english;
        opts.prefs.read(&config);
        opts.prefs.english |= english;
        if let Some(theme) = opts.theme {
            opts.prefs.dark = theme == "dark";
            opts.prefs.system = theme == "system";
        }
        Ok((
            Self {
                scope,
                runtime,
                config,
                profiles,
                history,
                requests: Default::default(),
                active: None,
                editing: None,
                version: version.map(Revision::new),
                remote: opts.remote,
                stdio: opts.stdio,
            },
            book,
        ))
    }
    pub fn synchronize(&mut self, book: &crate::center::Book) {
        let (config, profiles, version) = book.values();
        self.config = config;
        self.profiles = profiles;
        self.version = version.map(Revision::new);
    }
    // Only a theme/language edit may advance the stamp shared by running
    // requests. Hold the lock across the checked write so the runtime never
    // observes the replacement between rename and verification.
    pub fn save_appearance<T>(
        &mut self,
        book: &mut crate::center::Book,
        save: impl FnOnce(&mut crate::center::Book) -> T,
    ) -> T {
        let revision = self.version.as_ref().expect("persistent management");
        let mut stamp = revision.0.lock().unwrap();
        let result = save(book);
        let (config, _, version) = book.values();
        *stamp = version.expect("persistent management");
        self.config = config;
        result
    }
    pub fn permitted(&self) -> bool {
        !self.scope.host() || (self.config.setup_completed && !self.config.desktop.local_only)
    }
    pub fn release_history(&mut self) {
        if self.version.is_some() {
            self.history = None;
        }
    }
    fn refresh_history(&mut self) {
        if self.version.is_some() {
            let (mut h, _) = TranslationHistoryStore::load_with_issues();
            let _ = h.review(&self.config.desktop);
            self.history = Some(h);
        }
    }
    pub fn cancel(&mut self) {
        if let Some(job) = self.active.take() {
            self.requests.cancel(job.registration.request_id);
        }
    }
    pub fn current(&self) -> bool {
        self.version.as_ref().is_none_or(Revision::current)
    }
    #[cfg(feature = "standalone")]
    pub fn check_connection(
        &self,
        mut draft: AppConfig,
        mut saved: AppConfig,
        sample: bool,
        signal: aura_runtime::request::CancelSignal,
        complete: impl FnOnce(Result<aura_runtime::ConnectionResult, &'static str>) + Send + 'static,
    ) -> Result<(), &'static str> {
        if !self.current() || self.version.is_none() {
            return Err("记录或配置已变更，请取消后重试。");
        }
        if !self.remote {
            draft.desktop.local_only = true;
        }
        desktop::validate(&draft.desktop, &draft.provider, &draft.api_base_url)
            .map_err(|_| "本次运行仅允许本机翻译。")?;
        desktop::validate_model(&draft.desktop, &draft.model)
            .map_err(|_| "仅在本机翻译已阻止云端模型")?;
        if draft.api_base_url.starts_with("stdio:") && !self.stdio {
            return Err("本次运行未允许启动 MCP 程序。");
        }
        let version = self.version.clone().unwrap();
        // A confirmed proxy edit applies to the test only until Save.
        saved.desktop.proxy.clone_from(&draft.desktop.proxy);
        self.runtime
            .check_connection(
                draft,
                saved,
                sample,
                signal,
                move || version.current(),
                move |result| {
                    complete(result.map_err(|reason| {
                        if reason.contains("认证")
                            || reason.contains("401")
                            || reason.contains("403")
                        {
                            "认证失败，请检查 API Key 和访问权限。"
                        } else if sample {
                            "试译失败，请检查模型和服务设置。"
                        } else {
                            "无法连接服务，请检查地址或启动命令。"
                        }
                    }));
                },
            )
            .map_err(|_| "翻译任务过多，请稍后重试。")
    }
    pub fn start(
        &mut self,
        id: u64,
        text: &str,
        target: &Target,
        purpose: Purpose,
        pinned: bool,
        send: Sender<Event>,
    ) -> Result<(), String> {
        self.cancel();
        let mut c = self.config.clone();
        let automatic = purpose != Purpose::Hotkey;
        if !self.current()
            || !c.desktop.allows(&target.source.id)
            || !focused(target)
            || aura_runtime::windows_events::quiet()
        {
            return Err("选区已失效".into());
        }
        if automatic {
            if match purpose {
                Purpose::Clipboard(seq) => {
                    !c.clipboard_monitor_enabled()
                        || rune::clipboard::revision() != Some(seq)
                        || !crate::shared::win32::owns_copy(&target.source)
                }
                Purpose::Confirm => c.desktop.trigger(&target.source.id) == "off",
                _ => true,
            } {
                return Err("选区已失效".into());
            }
            apply_app_profile(&mut c, &self.profiles, &target.source.id)?;
        }
        self.authorize(&mut c)?;
        let origin = target.clone();
        self.dispatch(id,text,c,automatic,send,move || {
            !aura_runtime::windows_events::quiet() && (pinned || focused(&origin))
                && !matches!(purpose,Purpose::Clipboard(seq) if rune::clipboard::revision()!=Some(seq))
        })
    }
    fn authorize(&self, c: &mut AppConfig) -> Result<(), String> {
        if !self.permitted() {
            return Err("账号翻译已暂停".into());
        }
        if !self.current() {
            return Err("记录或配置已变更，请取消后重试。".into());
        }
        if !self.remote && !self.scope.host() {
            c.desktop.local_only = true
        }
        desktop::validate(&c.desktop, &c.provider, &c.api_base_url)?;
        if self.version.is_some() {
            aura_runtime::secrets::hydrate_api_key(c)?;
        }
        if c.provider == Provider::Mcp
            && c.api_base_url.starts_with("stdio:")
            && (!self.stdio
                || !c
                    .recipe
                    .stdio_approval
                    .as_ref()
                    .is_some_and(|a| a.matches(c)))
        {
            return Err("请重新确认 MCP 启动参数和凭据来源".into());
        }
        if !aura_runtime::readiness::is_translation_ready(c) {
            return Err(aura_runtime::readiness::build_runtime_status(c).summary);
        }
        Ok(())
    }
    pub fn exercise(&mut self, id: u64, send: Sender<Event>) -> Result<String, String> {
        if !crate::workload::active() || self.version.is_some() || self.history.is_some() {
            return Err("Fixture disabled".into());
        }
        self.cancel();
        let text = format!("Aura Stage 2 · synthetic {id}");
        self.dispatch(id, &text, self.config.clone(), true, send, || true)?;
        Ok(text)
    }
    fn dispatch(
        &mut self,
        id: u64,
        text: &str,
        c: AppConfig,
        automatic: bool,
        send: Sender<Event>,
        allowed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<(), String> {
        let target_lang = if c.source_lang == "auto" {
            desktop::choose_language(text, &c.target_lang, &c.recipe).to_owned()
        } else {
            c.target_lang.clone()
        };
        let intent = Intent {
            source_lang: c.source_lang.clone(),
            target_lang,
            text: text.into(),
            automatic,
            config: c,
        };
        self.start_panel(id, intent, send, allowed)
    }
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
    fn start_panel(
        &mut self,
        id: u64,
        intent: Intent,
        send: Sender<Event>,
        allowed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<(), String> {
        let (registration, cancel) = self.requests.register(id).map_err(|_| "选区已失效")?;
        let live = Arc::new(AtomicBool::new(true));
        let guard = live.clone();
        let version = self.version.clone();
        self.runtime.submit(
            cancel,
            intent.clone(),
            Sink(send.clone(), Default::default(), None),
            move || {
                guard.load(Ordering::Acquire)
                    && allowed()
                    && version.as_ref().is_none_or(Revision::current)
            },
            move |result| {
                let _ = send.send(Event::Complete(id, result));
            },
        )?;
        self.active = Some(Job {
            registration,
            intent,
            live,
        });
        Ok(())
    }

    pub fn finish(&mut self, id: u64, result: &Result<StreamCompletion, String>) -> bool {
        let Some(job) = self.active.take_if(|j| j.registration.request_id == id) else {
            return false;
        };
        self.record(job, result)
    }

    fn record(&mut self, job: Job, result: &Result<StreamCompletion, String>) -> bool {
        if !self.current() {
            return true;
        }
        if let Ok(done) = result {
            let q = &job.intent;
            if !done.cancelled
                && q.config.desktop.records(q.automatic)
                && self.config.desktop.records(q.automatic)
                && crate::guard::detect_sensitive_clipboard(&q.text).is_none()
                && crate::guard::detect_sensitive_clipboard(&done.translated_text).is_none()
                && job.registration.claim_history()
            {
                // Management may have deleted or repaired records while this
                // request was running. Never write back a cached pre-edit list.
                self.refresh_history();
                let Some(store) = &mut self.history else {
                    return false;
                };
                let failed = store.set_policy(&self.config.desktop).is_err()
                    || store
                        .record_success(
                            &q.text,
                            &done.translated_text,
                            &q.source_lang,
                            &q.target_lang,
                            &q.config,
                            done.usage.clone(),
                        )
                        .is_err();
                self.release_history();
                return failed;
            }
        }
        false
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
    fn editor_intent(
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

// Automatic requests resolve the rule against the exact source before
// authorization. A missing binding never falls through to another service.
pub(crate) fn apply_app_profile(
    config: &mut AppConfig,
    profiles: &TranslationProfilesStore,
    id: &str,
) -> Result<(), String> {
    if let Some(rule) = config
        .desktop
        .rule(id)
        .filter(|r| !r.profile.is_empty() && r.profile != config.active_profile_id)
    {
        profiles
            .find(&rule.profile)
            .ok_or("翻译方案已移除")?
            .apply_to_config(config);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn isolated(config: AppConfig) -> Service {
        let mut profiles = TranslationProfilesStore::default();
        profiles
            .profiles
            .push(aura_runtime::profiles::TranslationProfile::from_config(
                "default", "Test", &config,
            ));
        Service {
            runtime: Runtime::isolated().unwrap(),
            scope: RuntimeScope::NativeDev,
            config,
            history: Some(TranslationHistoryStore::load_with_issues().0),
            profiles,
            requests: Default::default(),
            active: None,
            editing: None,
            remote: false,
            stdio: false,
            version: None,
        }
    }

    #[test]
    fn tray_does_not_retain_the_persistent_history_after_startup_or_replay() {
        let (config, _, server) = aura_runtime::fixture::local();
        config.save().unwrap();
        let mut opts = Options::parse(["--listen".to_string()].into_iter()).unwrap();
        let (mut service, _) = Service::load(
            &mut opts,
            RuntimeScope::NativeDev,
            Runtime::isolated().unwrap(),
        )
        .unwrap();
        assert!(service.history.is_none());
        let (send, rx) = std::sync::mpsc::channel();
        let draft = Draft {
            profile: "default".into(),
            source: "auto".into(),
            target: "Chinese".into(),
            text: aura_runtime::fixture::SOURCE.into(),
        };
        let route = ReplayDestination::from_config(&config);
        service.manual(1, draft, &route, send).unwrap();
        loop {
            if let Event::Complete(1, done) =
                rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
            {
                assert_eq!(
                    done.as_ref().unwrap().translated_text,
                    aura_runtime::fixture::OUTPUT
                );
                assert!(!service.finish(1, &done));
                break;
            }
        }
        server.join().unwrap();
        assert!(service.history.is_none());
        assert_eq!(
            TranslationHistoryStore::load_with_issues().0.list().len(),
            1
        );
    }

    #[test]
    fn editor_replay_checks_current_and_original_stdio_launch_before_dispatch() {
        let mut c = AppConfig {
            provider: Provider::Mcp,
            api_base_url: "stdio:fixture".into(),
            model: "translate".into(),
            ..Default::default()
        };
        c.desktop.local_only = false;
        c.recipe.approved = c.api_base_url.clone();
        c.recipe.args = vec!["a".into()];
        c.recipe.stdio_approval = Some(
            serde_json::from_value(serde_json::json!({
                "command":"stdio:fixture","args":["a"],"env_name":"","use_api_key":false
            }))
            .unwrap(),
        );
        let mut service = isolated(c.clone());
        service.remote = true;
        service
            .history
            .as_mut()
            .unwrap()
            .record_success("hello", "你好", "English", "Chinese", &c, None)
            .unwrap();
        let e = service
            .editor_history(HistoryAction::List)
            .unwrap()
            .pop()
            .unwrap();
        let replay = editor::Replay {
            entry: Arc::new(e),
            original: true,
        };
        let approved = ReplayDestination::from_config(&c);
        let draft = Draft {
            profile: "default".into(),
            source: "auto".into(),
            target: "Chinese".into(),
            text: "hello".into(),
        };
        let resolve = |s: &Service| s.editor_intent(draft.clone(), &approved, Some(&replay));
        assert!(resolve(&service).is_err());
        service.stdio = true;
        assert_eq!(resolve(&service).unwrap().source_lang, "English");
        service.profiles.profiles[0].recipe.args[0] = "b".into();
        assert!(resolve(&service).is_err());
        c.recipe.args[0] = "b".into();
        assert!(
            service
                .editor_intent(
                    draft.clone(),
                    &ReplayDestination::from_config(&c),
                    Some(&replay)
                )
                .is_err()
        );
        service.profiles.profiles[0].recipe.args[0] = "a".into();
        service.editor_history(HistoryAction::Clear).unwrap();
        assert!(resolve(&service).is_err());
    }

    #[test]
    fn editor_storage_respects_session_only_and_revoked_settings() {
        let mut service = isolated(AppConfig::default());
        let draft = Draft {
            profile: "default".into(),
            source: "auto".into(),
            target: "Chinese".into(),
            text: "test".into(),
        };
        service.editor_save(Some(&draft)).unwrap();
        assert!(aura_runtime::editor::load_draft().unwrap().is_none());
        service.version = Some(Revision::new(
            aura_runtime::scope::SettingsVersion::capture().unwrap(),
        ));
        service.config.desktop.history = "none".into();
        service.editor_save(Some(&draft)).unwrap();
        assert!(aura_runtime::editor::load_draft().unwrap().is_none());
        service.config.desktop.history = "manual".into();
        service.editor_save(Some(&draft)).unwrap();
        assert_eq!(
            service.editor_seed(true).saved.unwrap(),
            Some(draft.clone())
        );
        service.config.save().unwrap();
        assert!(service.editor_save(None).is_err());
        assert_eq!(aura_runtime::editor::load_draft().unwrap(), Some(draft));
    }

    #[test]
    fn manual_result_requires_authorization_and_records_only_one_completed_request() {
        use aura_runtime::fixture;
        let (mut config, text, server) = fixture::local();
        config.desktop.history = "manual".into();
        let mut service = isolated(config);
        let draft = Draft {
            profile: service.config.active_profile_id.clone(),
            source: service.config.source_lang.clone(),
            target: service.config.target_lang.clone(),
            text,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let route = ReplayDestination::from_config(&service.config);
        service.scope = RuntimeScope::NativeDshDev;
        service.config.setup_completed = false;
        assert!(
            service
                .manual(1, draft.clone(), &route, tx.clone())
                .is_err()
        );
        service.scope = RuntimeScope::NativeDev;
        let mut stale = route.clone();
        stale.model.push('x');
        assert!(
            service
                .manual(2, draft.clone(), &stale, tx.clone())
                .is_err()
        );
        assert!(service.active.is_none() && rx.try_recv().is_err());
        service.manual(3, draft, &route, tx).unwrap();
        let mut stream = String::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
                Event::Delta(3, buf) => stream.push_str(&std::mem::take(&mut *buf.lock().unwrap())),
                Event::Complete(3, result) => {
                    assert_eq!(stream, fixture::OUTPUT);
                    assert_eq!(result.as_ref().unwrap().translated_text, stream);
                    assert!(!service.finish(3, &result));
                    assert!(!service.finish(3, &result));
                    break;
                }
                _ => panic!("unexpected manual translation event"),
            }
        }
        server.join().unwrap();
        let list = service.history.unwrap().list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].source_text, fixture::SOURCE);
    }

    #[test]
    fn shell_loopback_selection() {
        use crate::{
            session::Session,
            shared::{CursorAnchor, Source},
        };
        use aura_runtime::fixture;
        let (mut config, text, server) = fixture::local();
        config.desktop.history = "all".into();
        let target = Target {
            source: Source::fixture("fixture", 1, 2),
            point: CursorAnchor { x: 0., y: 0. },
        };
        let mut session = Session::default();
        let id = session.begin(target);
        session.offer(id, Some(&text)).unwrap();
        session.accept(id).unwrap();
        assert!(session.confirm(id, Some(&text), std::time::Instant::now()));
        let mut service = isolated(config.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        service
            .dispatch(id, &text, config, true, tx, || true)
            .unwrap();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
                Event::Delta(i, s) => {
                    session
                        .update(i, |p| {
                            p.output.push_str(&std::mem::take(&mut *s.lock().unwrap()))
                        })
                        .unwrap();
                }
                Event::Complete(i, result) => {
                    let done = result.as_ref().unwrap();
                    assert_eq!(session.panel().unwrap().output, fixture::OUTPUT);
                    assert_eq!(done.translated_text, fixture::OUTPUT);
                    assert_eq!(done.usage.as_ref().unwrap().total_tokens, 6);
                    session.update(i, |p| p.done = true).unwrap();
                    assert_eq!(session.copy(id), Some(fixture::OUTPUT));
                    assert!(!service.finish(id, &result));
                    assert!(!service.finish(id, &result));
                    assert!(service.requests.register(id).is_err());
                    assert_eq!(
                        TranslationHistoryStore::load_with_issues().0.list().len(),
                        1
                    );
                    break;
                }
                _ => panic!("unexpected event"),
            }
        }
        server.join().unwrap();
    }
}
