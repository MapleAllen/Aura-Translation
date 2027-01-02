//! Business side of the native shell. The desktop worker serializes changes to
//! its settings, request registry and history. Rune receives display data only.
mod manual;

use crate::{
    Event, Options,
    editor::{Command, Key},
    selection::{Purpose, Target, focused},
};
use aura_runtime::{
    Runtime, RuntimeScope,
    config::{AppConfig, Provider},
    desktop,
    diagnostics::{self, Code},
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
type Opened = (Service, Option<crate::center::Book>);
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
    pub fn open(opts: &mut Options) -> Result<Option<Opened>, Code> {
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
        let runtime = Runtime::start(scope).map_err(|_| Code::Storage)?;
        if opts.managed() {
            diagnostics::install_panic_hook();
            diagnostics::start();
        }
        Self::load(opts, scope, runtime)
    }
    pub(crate) fn load(
        opts: &mut Options,
        scope: RuntimeScope,
        runtime: Runtime,
    ) -> Result<Option<Opened>, Code> {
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
            let owner = match crate::center::Book::management() {
                Ok(owner) => owner,
                Err(issue @ (Code::Config | Code::Profiles | Code::SettingsConflict))
                    if opts.managed() && opts.launch != Some("login") =>
                {
                    diagnostics::record(issue);
                    // No editor, history, translation requests or desktop
                    // listeners exist until a future, clean startup.
                    crate::center::recovery::run(issue)?;
                    return Ok(None);
                }
                Err(code) => return Err(code),
            };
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
        Ok(Some((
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
        )))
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
        self.dispatch(id, text, c, automatic, send, move || {
            !aura_runtime::windows_events::quiet()
                && (pinned || focused(&origin))
                && !matches!(purpose, Purpose::Clipboard(seq) if rune::clipboard::revision() != Some(seq))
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
        if c.provider == Provider::Mcp {
            let approved = c.recipe.mcp_destination_approved(&c.api_base_url);
            if c.api_base_url.starts_with("stdio:") && (!self.stdio || !approved) {
                return Err("请重新确认 MCP 启动参数和凭据来源".into());
            }
            if !approved {
                return Err("请在翻译服务中确认 MCP 服务器".into());
            }
        }
        if self.version.is_some() {
            aura_runtime::secrets::hydrate_api_key(c)?;
        }
        // Readiness checks the credential source against the hydrated key.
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
mod tests;
