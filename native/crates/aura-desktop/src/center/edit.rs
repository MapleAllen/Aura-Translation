use super::{
    store::{Change, Fields, Origin, Outcome},
    *,
};
use crate::i18n::LANGUAGES;
use std::sync::mpsc::Sender;

pub(super) enum Source {
    Examples(Box<Book>),
    Live(Sender<crate::Event>),
    #[cfg(any(feature = "standalone", test))]
    Development(Sender<Option<Change>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    Stay,
    #[cfg(feature = "standalone")]
    InspectService(usize),
    Browse(usize),
    Page(Page),
    New,
    Copy,
    Close,
    Quit,
    Apps(Option<rules::Edit>),
    History(archive::Action),
    Setting(preferences::Field),
}

pub(super) struct Draft {
    origin: Origin,
    pub name: TextEdit,
    pub prompt: TextEdit,
    pub terms: TextEdit,
    from: String,
    to: String,
    second: String,
}
impl Draft {
    pub fn existing(f: &Fields) -> Self {
        Self {
            origin: Origin::Existing,
            name: TextEdit::new(&f.name),
            prompt: TextEdit::new(&f.prompt),
            terms: TextEdit::new(&f.terms),
            from: f.from.clone(),
            to: f.to.clone(),
            second: f.second.clone(),
        }
    }
    fn fields(&self) -> Fields {
        Fields {
            name: self.name.text.clone(),
            prompt: self.prompt.text.clone(),
            terms: self.terms.text.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            second: self.second.clone(),
        }
    }
    pub fn creating(&self) -> bool {
        self.origin != Origin::Existing
    }
    pub fn two_way(&self) -> bool {
        !self.second.is_empty()
    }
    pub fn toggle_two_way(&mut self) {
        self.from = "auto".into();
        self.second = if self.two_way() {
            String::new()
        } else if self.to == "English" {
            "Chinese".into()
        } else {
            "English".into()
        };
    }
    pub fn language(&self, menu: Menu) -> &str {
        if menu == Menu::To {
            &self.to
        } else if self.two_way() {
            &self.second
        } else {
            &self.from
        }
    }
    pub fn set_language(&mut self, menu: Menu, code: &str) {
        if menu == Menu::To {
            self.to = code.into()
        } else if self.two_way() {
            self.second = code.into()
        } else {
            self.from = code.into()
        }
    }
}

impl Center {
    pub(super) fn persistent(&self) -> bool {
        !matches!(self.source, Source::Examples(_))
    }
    // A blank draft uses the active service without losing the user's place
    // in the list. A duplicate takes its defaults from the browsed profile.
    pub(super) fn draft_base(&self) -> &store::Entry {
        &self.entries[if self.draft.origin == Origin::New {
            self.state.active
        } else {
            self.browsing
        }]
    }
    pub(super) fn lang<'a>(&self, code: &'a str) -> &'a str {
        LANGUAGES
            .iter()
            .find(|(value, _)| *value == code)
            .map_or(code, |(_, label)| self.tr(label))
    }
    pub(super) fn language_options(&self, menu: Menu) -> &'static [(&'static str, &'static str)] {
        if menu == Menu::To || self.draft.two_way() {
            &LANGUAGES[1..]
        } else {
            &LANGUAGES
        }
    }
    pub(super) fn menu_name(&self, menu: Menu) -> &'static str {
        self.tr(if menu == Menu::From && self.draft.two_way() {
            "第二语言"
        } else {
            menu.label()
        })
    }
    pub(super) fn pair(&self, f: &Fields) -> String {
        if f.second.is_empty() {
            format!("{}  →  {}", self.lang(&f.from), self.lang(&f.to))
        } else {
            format!("{}  ⇄  {}", self.lang(&f.second), self.lang(&f.to))
        }
    }
    pub(super) fn composing(&self) -> bool {
        #[cfg(feature = "standalone")]
        if let Some(form) = &self.connection {
            return form.composing();
        }
        match self.page {
            Page::Profiles => {
                self.draft.name.is_composing()
                    || self.draft.prompt.is_composing()
                    || self.draft.terms.is_composing()
            }
            Page::Apps => self.search.is_composing(),
            Page::History => self.recent.query.is_composing(),
            _ => false,
        }
    }
    pub(super) fn dirty(&self) -> bool {
        #[cfg(feature = "standalone")]
        if let Some(form) = &self.connection {
            return form.dirty();
        }
        let d = &self.draft;
        let f = &self.entries[self.browsing].fields;
        d.creating()
            || d.name.text != f.name
            || d.prompt.text != f.prompt
            || d.terms.text != f.terms
            || d.from != f.from
            || d.to != f.to
            || d.second != f.second
    }
    pub(super) fn close_request(&mut self, tx: &mut Tx) -> CloseResponse {
        #[cfg(feature = "standalone")]
        if let Some(f) = &mut self.connection {
            f.pending = None;
        }
        if self.saving.is_some() || self.composing() {
            return CloseResponse::Defer;
        }
        if !self.dirty() {
            return CloseResponse::Close;
        }
        self.dialog(Dialog::Unsaved(Next::Close), tx);
        CloseResponse::Defer
    }
    pub(super) fn leave(&mut self, next: Next, tx: &mut Tx) {
        if self.layer.is_some() || self.saving.is_some() || self.composing() {
            return;
        }
        if next == Next::Browse(self.browsing) && !self.draft.creating() {
            return;
        }
        #[cfg(feature = "standalone")]
        if let Some(f) = &mut self.connection {
            f.pending = None;
        }
        if self.dirty() {
            self.dialog(Dialog::Unsaved(next), tx)
        } else {
            self.proceed(next, tx)
        }
    }
    fn load_entry(&mut self, index: usize) {
        self.browsing = index;
        self.draft = Draft::existing(&self.entries[index].fields);
    }
    pub(super) fn discard(&mut self, next: Next, tx: &mut Tx) {
        self.layer = None;
        self.load_entry(self.browsing);
        self.notice = None;
        self.proceed(next, tx);
    }
    fn proceed(&mut self, next: Next, tx: &mut Tx) {
        #[cfg(feature = "standalone")]
        if self.connection.take().is_some() && next == Next::Stay {
            self.notice = None;
            tx.focus(
                if self.page == Page::Profiles {
                    "profile-service"
                } else {
                    "service"
                },
                tx.focus_visible(),
            );
            tx.instant();
            return;
        }
        if next != Next::Stay {
            self.notice = None
        }
        match next {
            Next::Stay => tx.focus(format!("profile-{}", self.browsing), tx.focus_visible()),
            Next::Browse(i) => {
                self.load_entry(i);
                tx.focus(format!("profile-{i}"), tx.focus_visible());
            }
            Next::New | Next::Copy => {
                let f = if next == Next::New {
                    Fields::blank()
                } else {
                    let mut copy = self.entries[self.browsing].fields.clone();
                    let prefix: String = copy.name.chars().take(48).collect();
                    let base = format!("{prefix} · {}", self.tr("副本"));
                    copy.name = base.clone();
                    let mut i = 2;
                    while self
                        .entries
                        .iter()
                        .any(|e| e.fields.name.to_lowercase() == copy.name.to_lowercase())
                    {
                        copy.name = format!("{base} {i}");
                        i += 1;
                    }
                    copy
                };
                self.draft = Draft::existing(&f);
                self.draft.origin = if next == Next::New {
                    Origin::New
                } else {
                    Origin::Duplicate
                };
                tx.focus("profile-name", true);
            }
            Next::Page(page) => {
                if self.page == Page::History {
                    self.leave_history();
                }
                self.page = page;
                if page == Page::History {
                    self.history_action(archive::Action::Open, tx);
                }
                tx.focus(page.id(), tx.focus_visible());
            }
            Next::Close => tx.close_window(),
            Next::Quit => self.quit(),
            #[cfg(feature = "standalone")]
            Next::InspectService(_) => unreachable!("service inspection has its own reply"),
            Next::Apps(_) | Next::History(_) | Next::Setting(_) => {
                unreachable!("management actions have no profile draft")
            }
        }
        tx.instant();
    }
    pub(super) fn reset_examples(&mut self, tx: &mut Tx) {
        if self.persistent() {
            return;
        }
        let mut fresh = Self::new_examples(self.appearance);
        fresh.page = self.page;
        *self = fresh;
        if self.page == Page::History {
            self.history_action(archive::Action::Open, tx);
        }
    }
    pub(super) fn new_examples(appearance: Appearance) -> Self {
        let book = Book::examples(appearance.english);
        let data = book.snapshot();
        Self::new(appearance, Source::Examples(Box::new(book)), data)
    }
    pub(super) fn activate(&mut self, index: usize, tx: &mut Tx) {
        if self.dirty() || self.composing() || self.saving.is_some() {
            return;
        }
        if self.managed && index == self.state.active {
            return;
        }
        #[cfg(feature = "standalone")]
        if self.managed && self.entries[index].needs_approval {
            self.page = Page::Profiles;
            self.load_entry(index);
            return self.open_connection(tx);
        }
        if self.persistent() && (!self.managed || self.entries[index].changes_service) {
            self.load_entry(index);
            self.dialog(Dialog::Activate, tx)
        } else {
            self.submit(
                Change::Activate(self.entries[index].id.clone()),
                Next::Stay,
                tx,
            )
        }
    }
    pub(super) fn save(&mut self, next: Next, tx: &mut Tx) {
        #[cfg(feature = "standalone")]
        if self.connection.is_some() {
            self.layer = None;
            return self.connection_action(connection::Action::Save(next), tx);
        }
        if self.composing() || !self.dirty() || self.saving.is_some() {
            return;
        }
        self.layer = None;
        let fields = self.draft.fields();
        if let Err(message) = fields.validate() {
            self.notice = Some((message, true));
            if message == store::INVALID_PROMPT {
                self.glossary = false;
            }
            tx.focus(
                match message {
                    store::INVALID_NAME => "profile-name",
                    store::INVALID_PROMPT => "profile-prompt",
                    _ => "to",
                },
                true,
            );
            return;
        }
        if (self.draft.origin == Origin::New || fields.terms != self.draft_base().fields.terms)
            && let Some((_, issue)) = store::term_issue(&fields.terms)
        {
            self.glossary = true;
            self.notice = Some((issue, true));
            tx.focus("profile-terms", true);
            return;
        }
        self.submit(
            Change::Save {
                base: self.draft_base().id.clone(),
                origin: self.draft.origin,
                fields,
            },
            next,
            tx,
        )
    }
    pub(super) fn confirm_profile(&mut self, d: Dialog, tx: &mut Tx) {
        if self.layer != Some(Layer::Dialog(d)) || self.dirty() || self.composing() {
            return;
        }
        let id = self.entries[self.browsing].id.clone();
        let change = match d {
            Dialog::Delete => Change::Delete(id),
            Dialog::Activate => Change::Activate(id),
            _ => return,
        };
        self.layer = None;
        self.submit(change, Next::Stay, tx)
    }
    pub(super) fn submit(&mut self, change: Change, next: Next, tx: &mut Tx) {
        if self.saving.is_some() {
            return;
        }
        self.saving = Some(next);
        self.notice = None;
        match &mut self.source {
            Source::Examples(book) => {
                let result = book.apply(change);
                self.saved(result, tx)
            }
            Source::Live(channel) => {
                if channel.send(Message::change(change)).is_err() {
                    self.saved(Err(store::FAILED), tx)
                }
            }
            #[cfg(any(feature = "standalone", test))]
            Source::Development(channel) => {
                if channel.send(Some(change)).is_err() {
                    self.saved(Err(store::FAILED), tx)
                }
            }
        }
    }
    pub(super) fn saved(&mut self, result: Outcome, tx: &mut Tx) {
        let Some(next) = self.saving.take() else {
            return;
        };
        if let Next::Apps(edit) = next {
            self.apps_saved(edit, result, tx);
            return;
        }
        if let Next::History(action) = next {
            self.history_updated(action, result, tx);
            return;
        }
        if let Next::Setting(f) = next {
            match result {
                Ok(data) => {
                    self.entries = data.entries;
                    self.state.rules = data.rules;
                    self.settings = data.settings;
                    self.reflect_settings();
                    self.reflect_appearance(f);
                    self.notice = data.warning.map(|warning| (warning, true));
                }
                Err(error) => self.notice = Some((error, true)),
            }
            tx.focus(self.setting_anchor(f), tx.focus_visible());
            return;
        }
        #[cfg(feature = "standalone")]
        if self.connection.is_some() {
            match result {
                Ok(data) => {
                    self.entries = data.entries;
                    self.settings = data.settings;
                    self.reflect_settings();
                    self.proceed(next, tx);
                    self.notice = data.warning.map(|w| (w, true));
                }
                Err(error) => self.notice = Some((error, true)),
            }
            return;
        }
        match result {
            Ok(data) => {
                self.entries = data.entries;
                self.state.active = data.active;
                self.state.rules = data.rules;
                self.load_entry(data.selected);
                if self.page != Page::Profiles {
                    tx.focus("profile", tx.focus_visible());
                    return;
                }
                if let Some(warning) = data.warning {
                    self.notice = Some((warning, true));
                    return;
                }
                self.notice = Some(("已保存", false));
                self.proceed(next, tx)
            }
            Err(message) => {
                self.notice = Some((message, true));
                tx.focus("profile-name", true)
            }
        }
    }
}
