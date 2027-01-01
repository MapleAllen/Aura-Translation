//! Global preferences and app rules only write config.json. They never
//! activate a profile, stage a credential or compact the history file.
use super::{
    Book, CHANGED, FAILED, Outcome, preferences::Field, prepare, profiles::validate_profile, rules,
};
use crate::triggers::chord;
use aura_runtime::{config::AppConfig, persist_global_config_change};

impl Book {
    pub(super) fn apps(&mut self, request: rules::Request) -> Outcome {
        use rules::{Edit, Request};
        self.check_revision()?;
        let mut prefs = self.config.read().unwrap().desktop.clone();
        let mut added = None;
        let mut warning = None;
        match request {
            Request::Refresh if self.version.is_some() => {
                self.catalog
                    .refresh(&prefs, crate::shared::win32::visible_apps());
            }
            Request::Add(path) if self.version.is_some() => {
                added = Some(self.catalog.add(&prefs, path)?);
            }
            Request::Apply(edit) => {
                {
                    let profiles = self.profiles.read().unwrap();
                    self.catalog.update(&mut prefs, edit, &profiles)?;
                    if let Edit::Profile(_, Some(i)) = edit {
                        let profile = &profiles.profiles[i];
                        validate_profile(profile)?;
                        if self.version.is_some() {
                            let mut candidate = self.config.read().unwrap().clone();
                            prepare(profile, &mut candidate)?;
                        }
                    }
                }
                if self.version.is_some() {
                    self.check_revision()?;
                    let saved =
                        persist_global_config_change(&self.config, &mut self.revision, |c| {
                            c.desktop = prefs
                        })
                        .map_err(|_| FAILED)?;
                    self.catalog.rebuild(&saved.desktop);
                    warning = self.advance_revision();
                } else {
                    self.config.write().unwrap().desktop = prefs;
                }
            }
            _ => return Err(rules::INVALID),
        }
        let mut snapshot = self.snapshot();
        snapshot.rules.added = added;
        snapshot.warning = warning;
        Ok(snapshot)
    }

    pub(super) fn setting(
        &mut self,
        field: Field,
        index: usize,
        custom: Option<String>,
    ) -> Outcome {
        if self.archive.is_none() || self.version.is_none() {
            return Err(CHANGED);
        }
        self.check_revision()?;
        #[cfg(feature = "standalone-package")]
        if field == Field::Login {
            if !super::preferences::login_available() || index > 1 || custom.is_some() {
                return Err(FAILED);
            }
            aura_runtime::autostart::set(index == 1)
                .map_err(|_| "无法访问开机启动设置。请检查系统权限或同名启动项。")?;
            return Ok(self.snapshot());
        }
        let mut updated = self.config.read().unwrap().clone();
        apply_setting(&mut updated, field, index, custom)?;
        self.check_revision()?;
        persist_global_config_change(&self.config, &mut self.revision, |c| *c = updated)
            .map_err(|_| "无法保存设置，已保留原值。")?;
        if matches!(field, Field::Scope | Field::Keep | Field::Days) {
            self.forget_history();
        }
        let warning = self.advance_revision();
        let mut snapshot = self.snapshot();
        snapshot.warning = warning;
        Ok(snapshot)
    }
}

fn apply_setting(
    updated: &mut AppConfig,
    field: Field,
    index: usize,
    custom: Option<String>,
) -> Result<(), &'static str> {
    if let Some(key) = custom {
        chord(&key).ok_or(FAILED)?;
        let slot = match field {
            Field::Shortcut => &mut updated.hotkey,
            Field::InputKey => &mut updated.desktop.manual_hotkey,
            _ => return Err(FAILED),
        };
        *slot = key;
    } else {
        field.apply(index, updated)?;
    }
    if matches!(field, Field::Shortcut | Field::InputKey)
        && let Some(key) = chord(&updated.hotkey)
        && Some(key) == chord(&updated.desktop.manual_hotkey)
    {
        return Err("快捷键冲突，请选择其他组合。");
    }
    Ok(())
}
