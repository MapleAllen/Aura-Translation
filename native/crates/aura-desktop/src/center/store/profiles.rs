//! Stage profile edits on copies. Activation and deletion share the same
//! checked two-file commit; only deletion manages stored credentials.
use super::{
    BOUND, Book, CHANGED, DUPLICATE, FAILED, Fields, IN_USE, MISSING, Origin, Outcome, ROUTE,
    prepare,
};
use aura_runtime::{
    config::{ApiKeyStorage, AppConfig, Provider},
    desktop,
    profiles::{TranslationProfile, TranslationProfilesStore, next_profile_id},
};

struct ProfileEdit {
    config: AppConfig,
    store: TranslationProfilesStore,
    selected: usize,
}

fn check_terms(profile: &TranslationProfile) -> Result<(), &'static str> {
    desktop::validate_terms(&profile.recipe).map_err(|_| "请检查术语库中的空白项或冲突译法")
}

pub(super) fn validate_profile(profile: &TranslationProfile) -> Result<(), &'static str> {
    Fields::read(profile).validate()?;
    check_terms(profile)
}

impl ProfileEdit {
    fn add(&mut self, origin: Origin, persistent: bool) -> Result<(), &'static str> {
        // A new ID never inherits keys, subprocess arguments or approvals.
        let base = &self.store.profiles[self.selected];
        let mut new = TranslationProfile::from_config(next_profile_id(), "", &AppConfig::default());
        if self
            .store
            .profiles
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(&new.id))
        {
            return Err(FAILED);
        }
        new.provider = base.provider.clone();
        new.model.clone_from(&base.model);
        new.available_models.clone_from(&base.available_models);
        if origin == Origin::Duplicate {
            new.recipe.preset.clone_from(&base.recipe.preset);
            new.recipe.stream.clone_from(&base.recipe.stream);
            new.recipe.timeout = base.recipe.timeout;
        }
        new.api_base_url = if base.provider == Provider::Mcp {
            base.provider.default_base_url().into()
        } else {
            if persistent && !aura_runtime::scope::host_managed() {
                desktop::validate(&self.config.desktop, &base.provider, &base.api_base_url)
                    .map_err(|_| ROUTE)?;
            }
            base.api_base_url.clone()
        };
        new.api_key_storage = ApiKeyStorage::System;
        self.selected = self.store.profiles.len();
        self.store.profiles.push(new);
        Ok(())
    }
}

impl Book {
    fn edit_profile(&self, id: &str) -> Result<ProfileEdit, &'static str> {
        let store = self.profiles.read().unwrap().snapshot();
        let selected = store
            .profiles
            .iter()
            .position(|p| p.id == id)
            .ok_or(MISSING)?;
        Ok(ProfileEdit {
            config: self.config.read().unwrap().clone(),
            store,
            selected,
        })
    }

    pub(super) fn save_profile(&mut self, id: &str, origin: Origin, fields: Fields) -> Outcome {
        let mut edit = self.edit_profile(id)?;
        fields.validate()?;
        if let Some(issue) =
            fields.glossary_issue(origin, &edit.store.profiles[edit.selected].recipe.terms)
        {
            return Err(issue);
        }
        let name = fields.name.trim().to_lowercase();
        let create = origin != Origin::Existing;
        if edit
            .store
            .profiles
            .iter()
            .enumerate()
            .any(|(i, p)| (create || i != edit.selected) && p.name.trim().to_lowercase() == name)
        {
            return Err(DUPLICATE);
        }
        if create {
            edit.add(origin, self.version.is_some())?;
        }
        let profile = &mut edit.store.profiles[edit.selected];
        fields.write(profile);
        check_terms(profile)?;
        self.commit_profile(edit, false)
    }

    pub(super) fn activate_profile(&mut self, id: String) -> Outcome {
        let mut edit = self.edit_profile(&id)?;
        validate_profile(&edit.store.profiles[edit.selected])?;
        edit.store.active_profile_id = id;
        self.commit_profile(edit, false)
    }

    pub(super) fn delete_profile(&mut self, id: &str) -> Outcome {
        let mut edit = self.edit_profile(id)?;
        if id == edit.store.active_profile_id || edit.store.profiles.len() <= 1 {
            return Err(IN_USE);
        }
        edit.store.delete(id, &mut edit.config).map_err(|_| BOUND)?;
        edit.selected = edit
            .store
            .profiles
            .iter()
            .position(|p| p.id == edit.store.active_profile_id)
            .ok_or(MISSING)?;
        self.commit_profile(edit, true)
    }

    fn commit_profile(&mut self, edit: ProfileEdit, deleting: bool) -> Outcome {
        let ProfileEdit {
            mut config,
            store,
            selected,
        } = edit;
        let active = store
            .profiles
            .iter()
            .find(|p| p.id == store.active_profile_id)
            .ok_or(MISSING)?;
        let warning = if let Some(version) = self.version {
            self.check_revision()?;
            if config.active_profile_id != store.active_profile_id {
                prepare(active, &mut config)?;
            } else {
                active.apply_to_config(&mut config);
            }
            let previous = if deleting {
                aura_runtime::secrets::hydrate_api_key(&mut config).map_err(|_| FAILED)?;
                Some(self.config.read().unwrap().clone())
            } else {
                None
            };
            if !version.current() {
                return Err(CHANGED);
            }
            let result = aura_runtime::persist_profile_config(
                &self.config,
                &self.profiles,
                previous.as_ref(),
                &mut config,
                &mut self.revision,
                Some(store),
            );
            match result {
                Ok(note) => self.advance_revision().or(note),
                Err(_) => {
                    if let Some(restored) = self.matching_revision() {
                        self.version = Some(restored)
                    } else if !version.current() {
                        return Err(CHANGED);
                    }
                    return Err(FAILED);
                }
            }
        } else {
            active.apply_to_config(&mut config);
            *self.profiles.write().unwrap() = store;
            *self.config.write().unwrap() = config;
            None
        };
        let mut snapshot = self.snapshot();
        snapshot.selected = selected;
        snapshot.warning = warning;
        Ok(snapshot)
    }
}
