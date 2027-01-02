//! Application paths belong to the storage worker. An edit references the
//! immutable row order of the last snapshot; the UI serializes all requests.
use super::APPS;
use aura_runtime::desktop::{Preferences, Rule, windows_apps};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) const INVALID: &str = "请选择本机应用的 .exe 文件。";
pub(super) const STALE: &str = "应用列表已变化，请刷新后重试。";
pub(super) const TRIGGERS: [&str; 5] = ["", "icon", "modifier", "instant", "off"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Default(bool),
    Permission(usize, Option<bool>),
    Trigger(usize, usize),
    Profile(usize, Option<usize>),
    Reset(usize),
}
impl Edit {
    pub fn index(self) -> Option<usize> {
        match self {
            Self::Default(_) => None,
            Self::Permission(i, _) | Self::Trigger(i, _) | Self::Profile(i, _) | Self::Reset(i) => {
                Some(i)
            }
        }
    }
    pub fn anchor(self) -> String {
        match self {
            Self::Default(_) => "default-on".into(),
            Self::Permission(i, _) => format!("allow-{i}"),
            Self::Trigger(i, _) => format!("trigger-{i}"),
            Self::Profile(i, _) => format!("binding-{i}"),
            Self::Reset(i) => format!("restore-{i}"),
        }
    }
}

pub(super) enum Request {
    Refresh,
    Add(PathBuf),
    Apply(Edit),
}

#[derive(Default)]
pub(super) struct Summary {
    pub items: Vec<Item>,
    pub default_on: bool,
    pub modifier: String,
    pub selection_on: bool,
    pub clipboard: bool,
    pub added: Option<usize>,
}
impl Summary {
    pub fn allowed(&self) -> usize {
        self.items.iter().filter(|a| a.enabled).count()
    }
}
pub(super) struct Item {
    pub name: String,
    pub file: String,
    pub rule: Rule,
    pub enabled: bool,
    inherited: Option<Box<Rule>>,
}
impl Item {
    pub fn custom(&self) -> bool {
        customized(&self.rule)
    }
    // Only removal of the entire entry exposes a different Windows rule.
    // Clearing one field on a surviving entry still follows global defaults.
    pub fn inherited_after(&self, edit: Edit) -> Option<&Rule> {
        let inherited = self.inherited.as_deref()?;
        let mut rule = self.rule.clone();
        match edit {
            Edit::Permission(_, None) => rule.enabled = None,
            Edit::Trigger(_, 0) => rule.trigger.clear(),
            Edit::Profile(_, None) => rule.profile.clear(),
            Edit::Reset(_) => return Some(inherited),
            _ => return None,
        }
        (!customized(&rule)).then_some(inherited)
    }
}
fn customized(rule: &Rule) -> bool {
    rule.enabled.is_some() || !rule.profile.is_empty() || !rule.trigger.is_empty()
}

struct Target {
    id: String,
    name: String,
    display: String,
}
#[derive(Default)]
pub(super) struct Catalog {
    targets: Vec<Target>,
    picked: Vec<String>,
    visible: Vec<String>,
}
fn executable(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() > 7
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..3] == *b":\\"
        && !id[2..].contains([':', '/'])
        && !id.chars().any(char::is_control)
        && !id.split('\\').any(|v| matches!(v, "." | ".."))
        && id.ends_with(".exe")
        && !id.ends_with("\\applicationframehost.exe")
        && !windows_apps::maintenance(id)
}
fn label(id: &str, stored: &str) -> String {
    let stem = Path::new(id)
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("Application");
    if stored.trim().is_empty()
        || stored.contains(['\\', '/'])
        || stored.chars().any(char::is_control)
    {
        windows_apps::label(id, stem.to_owned(), None)
    } else {
        stored.trim().to_owned()
    }
}
impl Catalog {
    pub fn examples(prefs: &mut Preferences) -> Self {
        let targets = APPS
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let id = format!(r"c:\examples\app-{i}.exe");
                if i >= 4 {
                    prefs.rules.insert(
                        id.clone(),
                        Rule {
                            enabled: Some(false),
                            name: name.to_string(),
                            ..Default::default()
                        },
                    );
                }
                Target {
                    id,
                    name: name.to_string(),
                    display: name.to_string(),
                }
            })
            .collect();
        Self {
            targets,
            ..Default::default()
        }
    }
    pub fn saved(prefs: &Preferences) -> Self {
        let mut catalog = Self::default();
        catalog.rebuild(prefs);
        catalog
    }
    pub fn refresh(&mut self, prefs: &Preferences, ids: Vec<String>) {
        self.visible = ids.into_iter().filter(|s| executable(s)).collect();
        self.rebuild(prefs);
    }
    pub fn add(&mut self, prefs: &Preferences, path: PathBuf) -> Result<usize, &'static str> {
        let id = path.to_str().ok_or(INVALID)?.to_lowercase();
        if !executable(&id)
            || !path.is_file()
            || std::env::current_exe().is_ok_and(|p| p.to_string_lossy().to_lowercase() == id)
        {
            return Err(INVALID);
        }
        if !self.picked.contains(&id) {
            self.picked.push(id.clone())
        }
        self.rebuild(prefs);
        let key = prefs.rule_id(&id);
        self.targets.iter().position(|t| t.id == key).ok_or(STALE)
    }
    pub fn rebuild(&mut self, prefs: &Preferences) {
        // Use exactly the same path grouping as desktop triggers. Preserve
        // conflicting per-version rules and entries for uninstalled apps.
        let mut names = BTreeMap::new();
        for (id, rule) in &prefs.rules {
            if !id.is_empty() && id != "self" {
                names.insert(id.clone(), label(id, &rule.name));
            }
        }
        for id in self.visible.iter().chain(&self.picked) {
            names
                .entry(prefs.rule_id(id).into_owned())
                .or_insert_with(|| label(id, ""));
        }
        self.targets = names
            .into_iter()
            .map(|(id, name)| Target {
                display: name.clone(),
                name,
                id,
            })
            .collect();
        self.targets.sort_by_cached_key(|t| t.name.to_lowercase());
        for group in self
            .targets
            .chunk_by_mut(|a, b| a.name.to_lowercase() == b.name.to_lowercase())
        {
            if group.len() < 2 {
                continue;
            }
            let ids = group.iter().map(|t| t.id.as_str()).collect::<Vec<_>>();
            let labels = windows_apps::differentiators(&ids, vec![String::new(); ids.len()]);
            for (target, difference) in group.iter_mut().zip(labels) {
                target.display = format!("{} · {difference}", target.name);
            }
        }
    }
    pub fn summary(&self, prefs: &Preferences, clipboard: bool) -> Summary {
        let inherited = windows_apps::inherited_rules(&prefs.rules);
        let redacted = |r: &Rule| Rule {
            name: String::new(),
            enabled: r.enabled,
            trigger: r.trigger.clone(),
            profile: r.profile.clone(),
        };
        let items = self
            .targets
            .iter()
            .map(|target| Item {
                name: target.display.clone(),
                file: Path::new(&target.id)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                enabled: prefs.app_enabled(&target.id),
                rule: prefs.rule(&target.id).map(redacted).unwrap_or_default(),
                inherited: inherited.get(&target.id).map(|r| Box::new(redacted(r))),
            })
            .collect();
        Summary {
            items,
            default_on: prefs.default_on,
            modifier: prefs.modifier.clone(),
            selection_on: matches!(prefs.selection.as_str(), "instant" | "modifier" | "icon"),
            clipboard,
            added: None,
        }
    }
    pub fn update(
        &self,
        prefs: &mut Preferences,
        change: Edit,
        profiles: &aura_runtime::profiles::TranslationProfilesStore,
    ) -> Result<(), &'static str> {
        if let Edit::Default(on) = change {
            prefs.default_on = on;
            return Ok(());
        }
        let target = self
            .targets
            .get(change.index().ok_or(STALE)?)
            .ok_or(STALE)?;
        let id = prefs.rule_id(&target.id).into_owned();
        let mut rule = prefs.rules.get(&id).cloned().unwrap_or_default();
        match change {
            Edit::Permission(_, enabled) => rule.enabled = enabled,
            Edit::Trigger(_, index) => rule.trigger = TRIGGERS.get(index).ok_or(STALE)?.to_string(),
            Edit::Profile(_, Some(i)) => {
                rule.profile = profiles.profiles.get(i).ok_or("翻译方案已移除")?.id.clone()
            }
            Edit::Profile(_, None) => rule.profile.clear(),
            Edit::Reset(_) => rule = Rule::default(),
            Edit::Default(_) => unreachable!(),
        }
        if customized(&rule) {
            rule.name = target.name.clone();
            prefs.rules.insert(id, rule);
        } else {
            prefs.rules.remove(&id);
        }
        windows_apps::normalize(&mut prefs.rules);
        Ok(())
    }
}
