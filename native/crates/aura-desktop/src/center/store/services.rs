//! Resolve the profile by ID on the desktop worker. The Rune form receives
//! only a redacted view, and never owns the active configuration or keys.
use super::{AppConfig, Book, CHANGED, FAILED, MISSING, Outcome};
use crate::center::{
    Next,
    connection::{Action, Config, Submission},
};

impl Book {
    fn service_target(&self, id: &str, inactive: bool) -> Result<AppConfig, &'static str> {
        if self.archive.is_none() || self.version.is_none() || aura_runtime::scope::host_managed() {
            return Err(CHANGED);
        }
        self.check_revision()?;
        let mut old = self.config.read().unwrap().clone();
        if inactive != (id != old.active_profile_id) {
            return Err(CHANGED);
        }
        if inactive {
            // Do not activate the route or require existing MCP approval just
            // to open the editor. This also replaces the active key and recipe.
            self.profiles
                .read()
                .unwrap()
                .find(id)
                .ok_or(MISSING)?
                .apply_to_config(&mut old);
        }
        Ok(old)
    }

    pub(in crate::center) fn inspect_service(&self, id: &str) -> Result<Config, &'static str> {
        self.service_target(id, true).map(|old| Config::read(&old))
    }

    pub(in crate::center) fn prepare_connection(
        &self,
        submission: Submission,
        action: Action,
    ) -> Result<(AppConfig, AppConfig), &'static str> {
        let old = self.service_target(submission.profile(), submission.inactive)?;
        submission.prepare(old, action)
    }

    pub(super) fn save_connection(&mut self, submission: Submission) -> Outcome {
        let inactive = submission.inactive;
        let migration_only = submission.migration_only;
        let (mut config, old) = self.prepare_connection(submission, Action::Save(Next::Stay))?;
        self.check_revision()?;
        let result = if inactive {
            let result = self.profiles.write().unwrap().persist_inactive_service(
                &old,
                &mut config,
                self.version.ok_or(CHANGED)?,
            );
            if result.is_ok() {
                self.revision += 1;
            }
            result
        } else if migration_only {
            // Moving an existing key cannot complete setup or approve a route.
            aura_runtime::persist_profile_config(
                &self.config,
                &self.profiles,
                Some(&old),
                &mut config,
                &mut self.revision,
                None,
            )
        } else {
            aura_runtime::persist_service(
                &self.config,
                &self.profiles,
                &old,
                &mut config,
                &mut self.revision,
            )
        };
        let warning = self.advance_revision();
        let note = result.map_err(|_| warning.unwrap_or(FAILED))?;
        let mut data = self.snapshot();
        data.warning = warning.or(note);
        Ok(data)
    }
}
