//! Host-owned scene catalogue. Discovery registers metadata only. The host
//! pins the entire approved contract before dispatch, including its validators.
//! Agents get task data, never mutable access to the registry or a management
//! command decoded from a proposal. Replacements use a separate registry.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Closed directory from spec/production.md. Adding a scene requires a new
/// catalogue entry, not a caller-supplied integer or a plugin-defined alias.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub enum Scene {
    S01, S02, S03, S04, S05, S06, S07, S08, S09, S10, S11, S12, S13, S14, S15,
}

impl Scene {
    pub const ALL: [Self; 15] = [
        Self::S01, Self::S02, Self::S03, Self::S04, Self::S05,
        Self::S06, Self::S07, Self::S08, Self::S09, Self::S10,
        Self::S11, Self::S12, Self::S13, Self::S14, Self::S15,
    ];

    pub const fn as_str(self) -> &'static str {
        const CODES: [&str; 15] = [
            "S01", "S02", "S03", "S04", "S05", "S06", "S07", "S08",
            "S09", "S10", "S11", "S12", "S13", "S14", "S15",
        ];
        CODES[self as usize]
    }
}

impl std::str::FromStr for Scene {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self, Error> {
        Self::ALL.into_iter().find(|s| s.as_str() == value).ok_or(Error::UnknownScene)
    }
}

/// Released semantic versions only. Scene versions are selected exactly.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self { major, minor, patch }
    }

    // Stable host APIs are backwards compatible within a major version.
    // For a pre-1.0 API require a matching minor, and pin 0.0.x exactly.
    fn supports(self, minimum: Self) -> bool {
        self >= minimum && self.major == minimum.major
            && (self.major != 0 || (self.minor == minimum.minor
                && (self.minor != 0 || self.patch == minimum.patch)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub scene: Scene,
    pub version: Version,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Trigger {
    pub input: String,
    pub index: String,
}

/// Identifiers refer to frozen manifest entries. Conditions are conjunctive,
/// languages are alternatives. Empty conditions/capabilities mean none required.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plugin {
    pub id: Identity,
    pub minimum_host_api: Version,
    pub languages: BTreeSet<String>,
    pub conditions: BTreeSet<String>,
    pub reads: BTreeSet<String>,
    pub writes: BTreeSet<String>,
    pub triggers: BTreeSet<Trigger>,
    pub requires: BTreeSet<String>,
    pub rules: BTreeSet<String>,
    pub agent_templates: BTreeSet<String>,
    pub validators: BTreeSet<String>,
    pub dependency_keys: BTreeSet<String>,
    pub acceptance: BTreeSet<String>,
}

/// Supplied from the host's actual target, never from a plugin declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    pub language: String,
    pub conditions: BTreeSet<String>,
    pub capabilities: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    UnknownScene,
    InvalidContract,
    UndeclaredRead,
    DuplicateIdentity,
    NotRegistered,
    ContractMismatch,
    IncompatibleApi,
    AlreadyEnabled,
    Disabled,
    UnsupportedLanguage,
    MissingCondition,
    MissingCapability,
}

impl Plugin {
    fn validate(&self) -> Result<(), Error> {
        fn valid(key: &str) -> bool {
            !key.is_empty() && key.trim() == key && !key.chars().any(char::is_control)
        }
        let required = [
            &self.languages, &self.reads, &self.writes, &self.rules,
            &self.agent_templates, &self.validators, &self.dependency_keys, &self.acceptance,
        ];
        if required.iter().any(|keys| keys.is_empty())
            || required.into_iter().chain([&self.conditions, &self.requires])
                .flatten().any(|key| !valid(key))
            || self.triggers.is_empty()
            || self.triggers.iter().any(|t| !valid(&t.index))
        {
            return Err(Error::InvalidContract);
        }
        if self.triggers.iter().any(|t| !self.reads.contains(&t.input)) {
            return Err(Error::UndeclaredRead);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Registry {
    api: Version,
    registered: BTreeMap<Identity, Plugin>,
    enabled: BTreeMap<Scene, Identity>,
    subscriptions: BTreeMap<Trigger, BTreeSet<Identity>>,
}

impl Registry {
    /// Construct a fresh catalogue before replacing the live registry. Only
    /// independently approved contracts acquire subscriptions. An unknown or
    /// duplicate approval invalidates the entire proposed catalogue.
    pub fn builtins(host_api: Version, approved: &[Plugin]) -> Result<Self, Error> {
        let mut registry = Self::new(host_api);
        for scene in Scene::ALL {
            let plugin = match scene {
                Scene::S01 => super::s01::pipeline::plugin(),
                Scene::S02 => super::s02::pipeline::plugin(),
                Scene::S03 => super::s03::pipeline::plugin(),
                Scene::S04 => super::s04::pipeline::plugin(),
                Scene::S05 => super::s05::pipeline::plugin(),
                Scene::S06 => super::s06::pipeline::plugin(),
                Scene::S07 => super::s07::pipeline::plugin(),
                Scene::S08 => super::s08::pipeline::plugin(),
                Scene::S09 => super::s09::pipeline::plugin(),
                Scene::S10 => super::s10::pipeline::plugin(),
                Scene::S11 => super::s11::pipeline::plugin(),
                Scene::S12 => super::s12::pipeline::plugin(),
                Scene::S13 => super::s13::pipeline::plugin(),
                Scene::S14 => super::s14::pipeline::plugin(),
                Scene::S15 => super::s15::pipeline::plugin(),
            };
            if plugin.id.scene != scene {
                return Err(Error::InvalidContract);
            }
            registry.register(plugin)?;
        }
        for contract in approved {
            registry.enable(contract)?;
        }
        Ok(registry)
    }

    pub fn new(host_api: Version) -> Self {
        Self {
            api: host_api,
            registered: BTreeMap::new(),
            enabled: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
        }
    }

    pub fn register(&mut self, plugin: Plugin) -> Result<(), Error> {
        if self.registered.contains_key(&plugin.id) {
            return Err(Error::DuplicateIdentity);
        }
        plugin.validate()?;
        self.registered.insert(plugin.id, plugin);
        Ok(())
    }

    /// The independent host allowlist pins all fields. A plugin cannot swap
    /// in a different validator under an already approved scene/version.
    pub fn enable(&mut self, approved: &Plugin) -> Result<(), Error> {
        let plugin = self.registered.get(&approved.id).ok_or(Error::NotRegistered)?;
        if plugin != approved {
            return Err(Error::ContractMismatch);
        }
        if !self.api.supports(plugin.minimum_host_api) {
            return Err(Error::IncompatibleApi);
        }
        if self.enabled.contains_key(&plugin.id.scene) {
            return Err(Error::AlreadyEnabled);
        }
        self.enabled.insert(plugin.id.scene, plugin.id);
        for trigger in &plugin.triggers {
            self.subscriptions.entry(trigger.clone()).or_default().insert(plugin.id);
        }
        Ok(())
    }

    /// Check again for each dispatch. Losing a capability blocks that target
    /// without implicitly selecting a different version or another language.
    pub fn resolve(&self, id: Identity, target: &Target) -> Result<&Plugin, Error> {
        let plugin = self.registered.get(&id).ok_or(Error::NotRegistered)?;
        if self.enabled.get(&id.scene) != Some(&id) {
            return Err(Error::Disabled);
        }
        if !plugin.languages.contains(&target.language) {
            return Err(Error::UnsupportedLanguage);
        }
        if !plugin.conditions.is_subset(&target.conditions) {
            return Err(Error::MissingCondition);
        }
        if !plugin.requires.is_subset(&target.capabilities) {
            return Err(Error::MissingCapability);
        }
        Ok(plugin)
    }

    /// Preserve blocked subscriptions and their reasons for coverage reporting.
    pub fn subscribers<'a>(
        &'a self,
        trigger: &Trigger,
        target: &'a Target,
    ) -> impl Iterator<Item = (Identity, Result<&'a Plugin, Error>)> + 'a {
        self.subscriptions.get(trigger).into_iter().flatten().copied()
            .map(move |id| (id, self.resolve(id, target)))
    }
}
