//! Windows process identities are lowercase full paths. A rule can cover several
//! paths, but window ownership and clipboard checks must still use the actual path.
use super::Rule;
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    path::Path,
    sync::OnceLock,
};

fn filename(id: &str) -> &str {
    id.rsplit('\\').next().unwrap_or(id)
}

pub fn maintenance(id: &str) -> bool {
    let Some(stem) = filename(id).strip_suffix(".exe") else {
        return false;
    };
    matches!(
        stem,
        "uninstall"
            | "uninstaller"
            | "uninst"
            | "setup"
            | "weaselsetup"
            | "install"
            | "installer"
            | "msiexec"
            | "update"
            | "updater"
            | "squirrel"
            | "crashpad_handler"
            | "crashreporter"
    ) || stem
        .strip_prefix("unins")
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn label(id: &str, description: String, shortcut: Option<&str>) -> String {
    let file = filename(id);
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    let known = match file {
        "git-bash.exe" => "Git Bash",
        "git-cmd.exe" => "Git CMD",
        "git-gui.exe" => "Git GUI",
        "githubdesktop.exe" => "GitHub Desktop",
        "qbittorrent.exe" => "qBittorrent",
        "jianyingpro.exe" => "剪映专业版",
        _ => "",
    };
    if !known.is_empty() {
        return known.into();
    }
    if description.eq_ignore_ascii_case("electron") || description.eq_ignore_ascii_case(stem) {
        if let Some(title) = shortcut.filter(|s| !s.is_empty()) {
            return title.into();
        }
        if description.eq_ignore_ascii_case("electron") {
            return stem.into();
        }
    }
    description
}

fn version_folder(folder: &str) -> bool {
    let v = folder.strip_prefix("app-").unwrap_or(folder);
    v.contains('.')
        && v.split('.')
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn group(id: &str) -> Option<String> {
    let (dir, file) = id.rsplit_once('\\')?;
    let stem = file.strip_suffix(".exe")?;
    static SYSTEM_ROOT: OnceLock<Option<String>> = OnceLock::new();
    let system_root =
        SYSTEM_ROOT.get_or_init(|| std::env::var("SystemRoot").ok().map(|s| s.to_lowercase()));
    if let Some(root) = system_root {
        if let Some(rest) = id
            .strip_prefix(root)
            .and_then(|s| s.strip_prefix("\\syswow64\\"))
        {
            return Some(format!("{root}\\system32\\{rest}"));
        }
    }
    let (root, version) = dir.rsplit_once('\\')?;
    // Require matching product and executable names. A version-like directory
    // alone is insufficient to associate arbitrary tools or independent installs.
    if version_folder(version) && filename(root).replace(' ', "") == stem.replace(' ', "") {
        return Some(format!("{root}\\{file}"));
    }
    None
}

pub(super) fn rule_id<'a>(rules: &BTreeMap<String, Rule>, id: &'a str) -> Cow<'a, str> {
    // Exact entries survive when the user previously configured conflicting versions.
    if rules.contains_key(id) {
        return Cow::Borrowed(id);
    }
    group(id).map_or(Cow::Borrowed(id), Cow::Owned)
}

fn aliases(rules: &BTreeMap<String, Rule>) -> BTreeMap<String, Vec<String>> {
    let mut aliases: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in rules.keys() {
        if let Some(key) = group(id) {
            aliases.entry(key).or_default().push(id.clone());
        }
    }
    aliases
}

fn same_policy(a: &Rule, b: &Rule) -> bool {
    (a.enabled, &a.trigger, &a.profile) == (b.enabled, &b.trigger, &b.profile)
}

fn common_rule<'a>(mut rules: impl Iterator<Item = &'a Rule>) -> Option<&'a Rule> {
    let first = rules.next()?;
    rules.all(|r| same_policy(r, first)).then_some(first)
}

/// Preview removal of the last override on each saved path. A surviving
/// group takes precedence; otherwise normalization can promote the remaining
/// versions only if they agree. Unrelated applications need no preview.
pub fn inherited_rules(rules: &BTreeMap<String, Rule>) -> BTreeMap<String, &Rule> {
    let mut inherited = BTreeMap::new();
    for (key, ids) in aliases(rules) {
        if let Some(group) = rules.get(&key) {
            if let Some(rule) = common_rule(ids.iter().map(|id| &rules[id])) {
                inherited.insert(key, rule);
            }
            inherited.extend(ids.into_iter().map(|id| (id, group)));
        } else if let Some(other) = ids
            .iter()
            .find(|id| !same_policy(&rules[*id], &rules[&ids[0]]))
        {
            // A removal can resolve a conflict only if it removes one of
            // this disagreeing pair. Scan even large groups at most twice.
            for id in [&ids[0], other] {
                let others = ids.iter().filter(|other| *other != id);
                if let Some(rule) = common_rule(others.map(|other| &rules[other])) {
                    inherited.insert(id.clone(), rule);
                }
            }
        } else if ids.len() > 1 {
            // A caller may still be inspecting unnormalized legacy rules.
            let first = &rules[&ids[0]];
            inherited.insert(ids[0].clone(), &rules[&ids[1]]);
            inherited.extend(ids.into_iter().skip(1).map(|id| (id, first)));
        }
    }
    inherited
}

pub fn normalize(rules: &mut BTreeMap<String, Rule>) {
    for (key, ids) in aliases(rules) {
        let group = rules.get(&key).into_iter();
        if common_rule(group.chain(ids.iter().map(|id| &rules[id]))).is_none() {
            continue;
        }
        for id in ids {
            let rule = rules.remove(&id).unwrap();
            rules.entry(key.clone()).or_insert(rule);
        }
    }
}

/// Same-name programs may share a publisher without sharing an identity.
pub fn differentiators(ids: &[&str], publishers: Vec<String>) -> Vec<String> {
    let unique = |values: &[String]| {
        values.iter().all(|v| !v.is_empty())
            && values
                .iter()
                .map(|v| v.to_lowercase())
                .collect::<HashSet<_>>()
                .len()
                == values.len()
    };
    if unique(&publishers) {
        return publishers;
    }
    fn parent_name(path: &Path) -> Option<&std::ffi::OsStr> {
        path.parent()?.file_name()
    }
    for part in [Path::file_stem, parent_name] {
        let labels: Vec<_> = ids
            .iter()
            .map(|id| {
                part(Path::new(id))
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        if unique(&labels) {
            return labels;
        }
    }
    (1..=ids.len()).map(|i| i.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::Preferences;

    const ROOT: &str = r"c:\apps\reader\reader.exe";
    const OLD: &str = r"c:\apps\reader\app-1.2.3\reader.exe";
    const NEW: &str = r"c:\apps\reader\app-2.0.1\reader.exe";

    #[test]
    fn maintenance_excludes_only_known_helpers() {
        for file in [
            "uninst.exe",
            "unins000.exe",
            "setup.exe",
            "update.exe",
            "msiexec.exe",
            "uninstall.exe",
        ] {
            assert!(maintenance(file));
        }
        assert!(!maintenance(r"c:\setup\editor.exe"));
        assert!(!maintenance("revouninpro.exe"));
        assert_eq!(
            label("githubdesktop.exe", "Electron".into(), None),
            "GitHub Desktop"
        );
        assert_eq!(
            label("editor.exe", "Electron".into(), Some("Editor Pro")),
            "Editor Pro"
        );
        for (file, title) in [
            ("git-bash.exe", "Git Bash"),
            ("git-cmd.exe", "Git CMD"),
            ("git-gui.exe", "Git GUI"),
        ] {
            assert_eq!(label(file, "Git for Windows".into(), None), title);
        }
    }

    #[test]
    fn old_rule_follows_upgrades_and_tray_changes_but_not_other_installs() {
        let mut p = Preferences {
            selection: "instant".into(),
            ..Default::default()
        };
        p.rules.insert(
            OLD.into(),
            Rule {
                enabled: Some(false),
                trigger: "icon".into(),
                profile: "local".into(),
                name: "Reader".into(),
            },
        );
        normalize(&mut p.rules);
        assert_eq!(p.rules.len(), 1);
        for id in [ROOT, OLD, NEW] {
            assert!(!p.app_enabled(id));
            assert_eq!(p.trigger(id), "off");
            assert_eq!(p.rule(id).unwrap().profile, "local");
        }
        for path in [
            r"d:\apps\reader\reader.exe",
            r"c:\apps\reader\app-other\reader.exe",
            r"c:\apps\reader\app-1.2.3\helper.exe",
        ] {
            assert!(p.rule(path).is_none());
        }
        let key = p.rule_id(NEW).into_owned();
        p.rules.get_mut(&key).unwrap().enabled = None;
        assert_eq!(p.trigger(ROOT), "icon");
        assert_eq!(p.trigger(OLD), "icon");
        p.rules.remove(&key);
        assert_eq!(p.trigger(NEW), "instant");
    }

    #[test]
    fn inheritance_preview_matches_removal_and_normalization() {
        let third = r"c:\apps\reader\app-3.0\reader.exe";
        for modes in [
            ["instant", "off", "icon", ""],
            ["icon", "instant", "instant", ""],
            ["", "instant", "icon", ""],
            ["", "instant", "icon", "icon"],
            ["", "instant", "icon", "off"],
            ["", "instant", "instant", "instant"],
        ] {
            let mut p = Preferences::default();
            for (id, trigger) in [ROOT, OLD, NEW, third].into_iter().zip(modes) {
                if !trigger.is_empty() {
                    p.rules.insert(
                        id.into(),
                        Rule {
                            trigger: trigger.into(),
                            name: id.into(),
                            ..Default::default()
                        },
                    );
                }
            }
            let inherited = inherited_rules(&p.rules);
            for id in p.rules.keys() {
                let mut edited = p.clone();
                edited.rules.remove(id);
                normalize(&mut edited.rules);
                assert_eq!(inherited.get(id).copied(), edited.rule(id));
            }
        }
    }

    #[test]
    fn conflicting_legacy_rules_stay_separate() {
        let mut p = Preferences::default();
        p.rules.insert(
            ROOT.into(),
            Rule {
                enabled: Some(true),
                ..Default::default()
            },
        );
        p.rules.insert(
            OLD.into(),
            Rule {
                enabled: Some(false),
                ..Default::default()
            },
        );
        normalize(&mut p.rules);
        assert_eq!(p.rules.len(), 2);
        assert!(!p.app_enabled(OLD));
        assert!(p.app_enabled(ROOT));
        p.rules.get_mut(OLD).unwrap().enabled = Some(true);
        normalize(&mut p.rules);
        assert_eq!(p.rules.len(), 1);
    }

    #[test]
    fn only_windows_system_directories_share_architecture_rules() {
        let root = std::env::var("SystemRoot").unwrap().to_lowercase();
        let x86 = format!(r"{root}\syswow64\odbcad32.exe");
        let x64 = format!(r"{root}\system32\odbcad32.exe");
        assert_eq!(group(&x86).as_deref(), Some(x64.as_str()));
        assert!(group(r"c:\other\syswow64\odbcad32.exe").is_none());
    }
}
