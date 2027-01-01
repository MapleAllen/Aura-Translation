//! The Rune thread owns the two text models, undo history and unsent draft.
//! Only explicit submission crosses to the desktop worker. A repaint, opening
//! history or restoring a window cannot schedule provider work.
pub(crate) mod benchmark;
mod input;
#[cfg(test)]
mod tests;
mod view;

use crate::{Event, Preferences, i18n::LANGUAGES, service::Buffer};
pub(crate) use aura_runtime::history::TranslationHistoryEntry as Entry;
use aura_runtime::{
    ReplayDestination,
    config::AppConfig,
    editor::{Draft, Placement},
    history::TranslationUsage,
    request::{CancelSignal, CancellationRegistry, RegisteredTranslation},
    translate::StreamCompletion,
};
use rune::{
    App, AppSpec, CloseResponse, CpuFirst, Key as InputKey, KeyEvent, TextEdit, Tx, WindowHandle,
};
use std::{
    sync::{Arc, Mutex, mpsc::Sender},
    time::{Duration, Instant},
};

const MIN: (f32, f32) = (670., 452.);
const INITIAL: (f32, f32) = (920., 578.);

#[derive(Clone)]
pub struct Choice {
    route: ReplayDestination,
    name: String,
    from: String,
    to: String,
    second: String,
}
impl Choice {
    pub fn new(c: &AppConfig, name: String) -> Self {
        let mut route = ReplayDestination::from_config(c);
        sanitize_endpoint(&route.provider, &mut route.api_base_url);
        Self {
            route,
            name,
            from: c.source_lang.clone(),
            to: c.target_lang.clone(),
            second: c.recipe.second.clone(),
        }
    }
}
// Never display credentials, query strings or fragments from malformed files.
// The worker independently validates the actual destination against live policy.
fn sanitize_endpoint(provider: &aura_runtime::config::Provider, endpoint: &mut String) {
    let syntax = aura_runtime::desktop::Preferences {
        local_only: false,
        ..Default::default()
    };
    if aura_runtime::desktop::validate(&syntax, provider, endpoint).is_err() {
        endpoint.clear();
    }
}
pub fn preview(mut entry: Entry) -> Entry {
    entry.api_base_url = entry.replay_endpoint().to_owned();
    sanitize_endpoint(&entry.provider, &mut entry.api_base_url);
    entry.error_message = None;
    entry
}
pub struct Seed {
    pub choices: Vec<Choice>,
    pub active: String,
    pub placement: Option<Placement>,
    pub pinned: bool,
    pub saved: Result<Option<Draft>, ()>,
    pub allow_save: bool,
    pub records: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    window: u64,
    request: u64,
}
impl Key {
    // Editor window epochs start at one; zero belongs to management history.
    pub fn history(request: u64) -> Self {
        Self { window: 0, request }
    }
    pub fn history_id(self) -> Option<u64> {
        (self.window == 0).then_some(self.request)
    }
}

#[derive(Clone)]
pub struct Replay {
    pub entry: Arc<Entry>,
    pub original: bool,
}
pub struct Submission {
    pub key: Key,
    pub registration: RegisteredTranslation,
    pub signal: CancelSignal,
    pub draft: Draft,
    pub approved: ReplayDestination,
    pub replay: Option<Replay>,
}
pub enum HistoryAction {
    List,
    Delete(String),
    Clear,
}
pub enum Command {
    Manual(Draft, ReplayDestination, crate::shared::CursorAnchor),
    Submit(Submission),
    Cancel(Key),
    Chunk(Key, Buffer),
    Retry(Key, u8),
    Complete(Key, String, Result<StreamCompletion, String>),
    History(u64, HistoryAction),
    Save(u64, Option<Draft>),
    Placement(Placement),
    Copy(u64, String),
    Copied(u64, bool),
    OpenFailed,
    Closed,
    ConfirmQuit,
    Quit,
}
impl From<Command> for Event {
    fn from(value: Command) -> Event {
        Event::Editor(Box::new(value))
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    From,
    To,
    Profile,
}
#[derive(Clone)]
enum Next {
    New,
    Close,
    Quit,
    Load(Arc<Entry>),
    Restore(Draft),
    Replay(Replay),
}
enum Page {
    Edit,
    Draft,
    Pick(Picker),
    History,
    Details(Arc<Entry>),
    Replay(Replay),
    Delete(Arc<Entry>),
    Clear,
    Unsaved(Next),
    Saving(Option<Draft>, Option<Next>),
}
struct Running {
    key: Key,
    draft: Draft,
    text: String,
    retry: Option<u8>,
    model: String,
}
struct Answer {
    draft: Draft,
    text: String,
    target: String,
    model: String,
    usage: Option<TranslationUsage>,
}
pub struct Editor {
    compact: bool,
    submitting: bool,
    send: Sender<Event>,
    prefs: Preferences,
    window: Arc<Mutex<Option<WindowHandle>>>,
    epoch: u64,
    next_id: u64,
    registry: CancellationRegistry,
    running: Option<Running>,
    answer: Option<Answer>,
    seed: Seed,
    pinned: bool,
    profile: usize,
    from: String,
    to: String,
    input: TextEdit,
    baseline: String,
    loaded: Option<Arc<Entry>>,
    page: Page,
    query: TextEdit,
    history: Vec<Arc<Entry>>,
    status_filter: Option<aura_runtime::history::TranslationHistoryStatus>,
    pair_filter: Option<(String, String)>,
    history_revision: u64,
    loading: bool,
    status: String,
    feedback: Option<(&'static str, Instant)>,
    error: bool,
}

pub fn application(seed: Seed, opts: crate::Options, send: Sender<Event>) -> App<Editor> {
    // The old two-pane view is only available to the explicit Stage 3 tools.
    let compact = crate::PACKAGED || !opts.editor || opts.input;
    let mut spec = if compact {
        AppSpec::without_init("Aura Translation · Input", input::INITIAL, input::render)
    } else {
        AppSpec::without_init("Aura Translation · Native Dev", INITIAL, view::render)
    };
    spec.min_size = Some(if compact { input::MIN } else { MIN });
    spec.poll = Some(Editor::poll);
    let mut editor = Editor::new(seed, opts.prefs, send);
    if compact {
        editor.compact = true;
        editor.use_active_profile();
    }
    let slot = editor.window.clone();
    let mut app = spec
        .with_state(editor)
        .args(vec![])
        .windowless()
        .keep_running()
        .cpu_first(CpuFirst::Only)
        .on_window(move |w| {
            *slot.lock().unwrap() = Some(w.clone());
        })
        .on_key_capture(Editor::key)
        .on_close_request(Editor::close_request)
        .on_close(Editor::closed)
        .on_open_failed(|s, _, _| s.post(Command::OpenFailed));
    if compact {
        app = app.titlebar(rune::Titlebar::new(input::HEADER).controls(false));
    }
    let handle = app.handle();
    app = app.on_ready(move |_| {
        handle.update(move |s, tx| {
            s.ready(tx);
            if opts.input {
                eprintln!("AURA_INPUT_READY")
            } else if opts.editor && opts.port.is_some() {
                eprintln!("AURA_EDITOR_READY")
            }
        })
    });
    if !crate::PACKAGED && opts.editor_check {
        app = benchmark::observe(app);
    }
    app
}

impl Editor {
    fn new(seed: Seed, prefs: Preferences, send: Sender<Event>) -> Self {
        let active = seed
            .choices
            .iter()
            .position(|p| p.route.active_profile_id == seed.active)
            .unwrap_or(0);
        let p = &seed.choices[active];
        let mut s = Self {
            compact: false,
            submitting: false,
            send,
            prefs,
            window: Default::default(),
            epoch: 1,
            next_id: 0,
            registry: Default::default(),
            running: None,
            answer: None,
            pinned: seed.placement.map_or(seed.pinned, |p| p.pinned),
            profile: active,
            from: p.from.clone(),
            to: p.to.clone(),
            input: TextEdit::default(),
            baseline: String::new(),
            loaded: None,
            page: Page::Edit,
            query: TextEdit::default(),
            history: vec![],
            history_revision: 0,
            status_filter: None,
            pair_filter: None,
            loading: false,
            status: String::new(),
            feedback: None,
            error: false,
            seed,
        };
        match s.seed.saved.clone() {
            Ok(Some(d)) => s.restore(d),
            Err(()) => s.notice("无法读取已保存的草稿。", true),
            _ => {}
        }
        s
    }
    fn tr(&self, key: &'static str) -> &'static str {
        self.prefs.text(key)
    }
    pub fn preferences(&mut self, p: Preferences) {
        self.prefs = p;
    }
    pub fn configure(&mut self, choices: Vec<Choice>, active: String, records: bool) {
        let changed = self.seed.active != active;
        let current = &self.choice().route.active_profile_id;
        let selected = choices
            .iter()
            .position(|c| c.route.active_profile_id == *current);
        let follow = changed
            || selected.is_none()
            || selected.is_some_and(|i| {
                self.choice().from != choices[i].from || self.choice().to != choices[i].to
            });
        self.profile = selected.filter(|_| !changed).unwrap_or_else(|| {
            choices
                .iter()
                .position(|c| c.route.active_profile_id == active)
                .unwrap_or(0)
        });
        self.seed.choices = choices;
        self.seed.active = active;
        self.seed.allow_save = records;
        self.seed.records = records;
        if follow {
            self.from = self.choice().from.clone();
            self.to = self.choice().to.clone();
            // Keep the history binding: a settings edit must not turn a
            // loaded record into a fresh, unconfirmed manual submission.
            if matches!(self.page, Page::Replay(_) | Page::Pick(_)) {
                self.page = Page::Edit;
            }
        }
    }
    fn post(&self, cmd: Command) {
        let _ = self.send.send(cmd.into());
    }
    fn choice(&self) -> &Choice {
        &self.seed.choices[self.profile]
    }
    fn draft(&self) -> Draft {
        Draft {
            text: self.input.text.clone(),
            source: self.from.clone(),
            target: self.to.clone(),
            profile: self.choice().route.active_profile_id.clone(),
        }
    }
    fn composing(&self) -> bool {
        self.input.is_composing() || self.query.is_composing()
    }
    pub fn dirty(&self) -> bool {
        (!self.compact || !self.input.text.is_empty()) && self.input.text != self.baseline
    }
    fn notice(&mut self, msg: impl Into<String>, error: bool) {
        self.status = msg.into();
        self.error = error;
    }
    fn flash(&mut self, msg: &'static str, tx: &mut Tx) {
        let d = Duration::from_millis(1900);
        self.feedback = Some((msg, Instant::now() + d));
        tx.wake_after(d);
    }
    fn poll(&mut self, _: f64, tx: &mut Tx) -> bool {
        if let Some((_, until)) = self.feedback {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.feedback = None;
                return true;
            }
            tx.wake_after(left);
        }
        false
    }
    fn ready(&mut self, tx: &mut Tx) {
        if self.compact {
            self.focus_input(tx);
            return;
        }
        if let Some(w) = self.window.lock().unwrap().as_ref() {
            w.set_always_on_top(self.pinned);
            if let Some(p) = self.seed.placement {
                let displays = rune::displays();
                if let Some(d) = displays.iter().find(|d| {
                    let ((x, y), (width, height)) = d.work_area();
                    (x..x.saturating_add_unsigned(width)).contains(&p.x)
                        && (y..y.saturating_add_unsigned(height)).contains(&p.y)
                }) {
                    let ((x, y), (width, height)) = d.work_area();
                    let size = (
                        p.width
                            .clamp(MIN.0, (width as f32 / d.scale as f32).max(MIN.0)),
                        p.height
                            .clamp(MIN.1, (height as f32 / d.scale as f32).max(MIN.1)),
                    );
                    let left =
                        p.x.min(
                            x.saturating_add_unsigned(width)
                                .saturating_sub((size.0 * d.scale as f32) as i32),
                        )
                        .max(x);
                    let top =
                        p.y.min(
                            y.saturating_add_unsigned(height)
                                .saturating_sub((size.1 * d.scale as f32) as i32),
                        )
                        .max(y);
                    w.set_position((left, top));
                    w.resize_instant(size);
                }
            }
        }
        tx.focus("source", false);
        tx.instant();
    }
    fn capture_placement(&mut self) {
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
    fn pin(&mut self) {
        self.pinned = !self.pinned;
        if let Some(w) = self.window.lock().unwrap().as_ref() {
            w.set_always_on_top(self.pinned)
        }
        self.capture_placement();
    }
    fn close_request(&mut self, tx: &mut Tx) -> CloseResponse {
        if self.composing() || self.submitting || matches!(self.page, Page::Saving(..)) {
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
    fn closed(&mut self, _: &mut Tx) {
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
    pub fn request_exit(&mut self, tx: &mut Tx) {
        self.request(Next::Quit, tx)
    }
    fn request(&mut self, action: Next, tx: &mut Tx) {
        if self.composing() || self.submitting || matches!(self.page, Page::Saving(..)) {
            return;
        }
        if let Next::Replay(r) = &action
            && (self.running.is_some()
                || !matches!(&self.page,Page::Replay(p) if p.entry==r.entry && p.original==r.original))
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
    fn proceed(&mut self, action: Next, tx: &mut Tx) {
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
    fn restore(&mut self, d: Draft) {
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
    fn save(&mut self, keep: bool, next: Option<Next>) {
        if self.composing() || self.submitting || matches!(self.page, Page::Saving(..)) {
            return;
        }
        if keep && self.input.text.is_empty() || self.running.is_some() && next.is_none() {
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
    fn select(&mut self, which: Picker, index: usize) {
        if self.running.is_some() {
            return;
        }
        match which {
            Picker::From => self.from = LANGUAGES[index].0.into(),
            Picker::To => self.to = LANGUAGES[index].0.into(),
            Picker::Profile => {
                self.profile = index;
                self.from = self.choice().from.clone();
                self.to = self.choice().to.clone();
            }
        }
        self.page = Page::Edit;
        self.notice("", false);
    }
    fn swap(&mut self) {
        if self.from == "auto" || self.running.is_some() || self.composing() {
            return;
        }
        std::mem::swap(&mut self.from, &mut self.to);
        if !self.dirty()
            && let Some(a) = &self.answer
            && !a.text.is_empty()
            && a.draft.text == self.input.text
            && a.draft.source == self.to
            && a.target == self.from
        {
            self.input.replace_text_recorded(a.text.clone());
        }
    }
    fn can_send(&self) -> bool {
        self.running.is_none()
            && !self.composing()
            && !self.input.text.trim().is_empty()
            && self.input.text.chars().count() <= 32000
            && aura_runtime::desktop::validate_language_pair(&self.from, &self.to).is_ok()
    }
    fn submit(&mut self, replay: Option<Replay>) {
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
                || !matches!(&self.page,Page::Replay(p) if p.entry==r.entry && p.original==r.original)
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
    fn cancel(&mut self) {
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
    fn history(&mut self, action: HistoryAction, tx: &mut Tx) {
        if self.composing() || self.running.is_some() || self.loading {
            return;
        }
        self.page = Page::History;
        self.history_revision += 1;
        self.loading = true;
        self.history.clear();
        self.post(Command::History(self.history_revision, action));
        tx.focus("search", false);
    }
    fn next_pair(&mut self) {
        let mut pairs = vec![];
        for e in &self.history {
            let pair = (e.source_lang.clone(), e.target_lang.clone());
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
        let next = self
            .pair_filter
            .as_ref()
            .and_then(|p| pairs.iter().position(|v| v == p))
            .map_or(0, |i| i + 1);
        self.pair_filter = pairs.get(next).cloned();
    }
    pub fn listed(&mut self, revision: u64, result: Result<Vec<Entry>, String>) {
        if self.history_revision != revision {
            return;
        }
        self.loading = false;
        match result {
            Ok(entries) => {
                if self.pair_filter.as_ref().is_some_and(|(a, b)| {
                    !entries
                        .iter()
                        .any(|e| *a == e.source_lang && *b == e.target_lang)
                }) {
                    self.pair_filter = None
                }
                self.history = entries.into_iter().map(Arc::new).collect();
                self.notice("", false);
            }
            Err(msg) => {
                self.history.clear();
                self.notice(msg, true)
            }
        }
    }
    pub fn copied(&mut self, epoch: u64, ok: bool, tx: &mut Tx) {
        if self.epoch == epoch {
            self.flash(if ok { "已复制" } else { "复制失败" }, tx)
        }
    }
    fn back(&mut self, tx: &mut Tx) {
        self.page = match &self.page {
            Page::Details(_) | Page::Clear => Page::History,
            Page::Delete(e) => Page::Details(e.clone()),
            Page::Replay(r) => Page::Details(r.entry.clone()),
            Page::Saving(..) => return,
            Page::Edit => {
                self.request(Next::Close, tx);
                return;
            }
            _ => Page::Edit,
        };
        if matches!(self.page, Page::Edit) {
            self.loading = false;
            self.history_revision += 1;
            self.history.clear();
            tx.focus("source", false);
        }
    }
    fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.compact {
            return self.input_key(event, tx);
        }
        if self.composing() || event.mods.alt || event.mods.shift || tx.key_repeat() {
            return false;
        }
        if event.key == InputKey::Escape {
            self.back(tx);
            return true;
        }
        if !matches!(self.page, Page::Edit) {
            return false;
        }
        if event.key == InputKey::Enter && event.mods.cmd {
            self.submit(None)
        } else if event.is_command('s') {
            self.save(true, None)
        } else if event.is_command('n') {
            self.request(Next::New, tx)
        } else if event.is_command('h') {
            self.history(HistoryAction::List, tx)
        } else {
            return false;
        }
        true
    }
}
