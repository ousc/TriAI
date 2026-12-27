//! Resource choices come from a trusted picker. Diagnostic reports are
//! constructed from counters, never from serialized settings or log strings.
use super::{Admin, Handles};
use crate::protocol::{
    Error, Scope,
    local::{LocalInput, LocalOutput},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub directory: PathBuf,
    pub capacity_bytes: u64,
    pub parallelism: u32,
    pub model: Option<PathBuf>,
}

/// Re-evaluate policy at save time and on startup, including occupied bytes.
pub struct Policy {
    pub directories: BTreeSet<PathBuf>,
    pub models: BTreeSet<PathBuf>,
    pub occupied_bytes: u64,
    pub maximum_bytes: u64,
    pub max_parallelism: u32,
}

impl Settings {
    pub fn validate(&self, policy: &Policy) -> Result<(), Error> {
        if self.capacity_bytes == 0
            || self.capacity_bytes < policy.occupied_bytes
            || self.capacity_bytes > policy.maximum_bytes
            || self.parallelism == 0
            || self.parallelism > policy.max_parallelism
        {
            return Err(Error::BadQuery);
        }
        if !policy.directories.contains(&self.directory)
            || self.directory.canonicalize().map_err(|_| Error::BadQuery)? != self.directory
        {
            return Err(Error::Forbidden);
        }
        let meta = fs::metadata(&self.directory).map_err(|_| Error::BadQuery)?;
        if !meta.is_dir() || meta.permissions().readonly() {
            return Err(Error::BadQuery);
        }
        if let Some(model) = &self.model {
            if !policy.models.contains(model)
                || model.canonicalize().map_err(|_| Error::BadQuery)? != *model
            {
                return Err(Error::Forbidden);
            }
            if !model.is_file()
                || fs::File::open(model)
                    .map_err(|_| Error::BadQuery)?
                    .metadata()
                    .map_err(|_| Error::BadQuery)?
                    .len()
                    == 0
            {
                return Err(Error::BadQuery);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Default)]
pub struct Metrics {
    pub queued: u32,
    pub running: u32,
    pub expired: u32,
    pub cancelled: u32,
    pub failed: u32,
}

impl Admin {
    pub fn resources(
        &self,
        scope: &Scope<'_>,
        policy: &Policy,
    ) -> Result<(String, Option<Settings>), Error> {
        self.authorize(scope, scope.workspace)?;
        let record = self.read::<Settings>("settings")?;
        if let Some(value) = &record.value {
            value.validate(policy)?
        }
        Ok((record.revision.to_string(), record.value))
    }
    pub fn settings(
        &self,
        scope: &Scope<'_>,
        input: LocalInput,
        handles: &mut impl Handles<Settings>,
        policy: &Policy,
        metrics: Metrics,
    ) -> Result<LocalOutput, Error> {
        match input {
            LocalInput::SettingsGet { workspace } => {
                self.authorize(scope, &workspace)?;
                let (revision, value) = self.resources(scope, policy)?;
                let settings = match value {
                    Some(value) => handles.issue(scope, value)?,
                    None => "default".into(),
                };
                Ok(LocalOutput::SettingsGet { revision, settings })
            }
            LocalInput::SettingsSave {
                workspace,
                revision,
                settings,
            } => {
                self.authorize(scope, &workspace)?;
                let next = handles.resolve(scope, &settings)?;
                next.validate(policy)?;
                let old = self.read::<Settings>("settings")?;
                let effective_scope = if old
                    .value
                    .as_ref()
                    .is_none_or(|s| s.directory != next.directory || s.model != next.model)
                {
                    "restart"
                } else {
                    "next_job"
                };
                let revision = self.write("settings", &revision, Some(next))?;
                Ok(LocalOutput::SettingsSave {
                    revision,
                    effective_scope: effective_scope.into(),
                })
            }
            LocalInput::Diagnostics { workspace } => {
                self.authorize(scope, &workspace)?;
                let record = self.read::<Settings>("settings")?;
                let report = serde_json::json!({
                    "metrics":metrics,"revision":record.revision.to_string(),
                    "capacity_bytes":record.value.as_ref().map(|s|s.capacity_bytes.to_string()),
                    "parallelism":record.value.as_ref().map(|s|s.parallelism),
                    "model_configured":record.value.is_some_and(|s|s.model.is_some())
                });
                Ok(LocalOutput::Diagnostics {
                    report: report.to_string(),
                })
            }
            _ => Err(Error::BadQuery),
        }
    }
}
