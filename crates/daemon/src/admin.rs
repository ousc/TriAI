//! Server-owned settings and workspace registrations. Never deserialize a
//! client-supplied file path as a grant. Handle providers must scope handles
//! to the authenticated connection, workspace and staged content type.
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Mutex,
};
use triai_core::workspace::Inputs;

pub trait Handles<T> {
    fn resolve(&self, scope: &Scope<'_>, handle: &str) -> Result<T, Error>;
    fn issue(&mut self, scope: &Scope<'_>, value: T) -> Result<String, Error>;
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    workspace: String,
    revision: u64,
    value: Option<T>,
}

/// One writer process per data directory. Serialize independent windows and
/// separate store instances within that process across read/compare/rename.
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub struct Admin {
    dir: PathBuf,
    workspace: String,
}

impl Admin {
    /// The service supplies its own protected data directory.
    pub fn open(dir: &Path, workspace: &str) -> Result<Self, Error> {
        if workspace.trim().is_empty() || !dir.is_dir() {
            return Err(Error::BadQuery);
        }
        Ok(Self {
            dir: dir.canonicalize().map_err(|_| Error::Internal)?,
            workspace: workspace.to_owned(),
        })
    }

    fn authorize(&self, scope: &Scope<'_>, workspace: &str) -> Result<(), Error> {
        if !scope.permissions.contains(&Permission::Manage)
            || scope.workspace != self.workspace
            || workspace != self.workspace
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    fn path(&self, kind: &str) -> PathBuf {
        self.dir.join(format!(
            "{kind}-{:x}.json",
            Sha256::digest(self.workspace.as_bytes())
        ))
    }
    fn read<T: DeserializeOwned>(&self, kind: &str) -> Result<Record<T>, Error> {
        let file = match File::open(self.path(kind)) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Record {
                    workspace: self.workspace.clone(),
                    revision: 0,
                    value: None,
                });
            }
            Err(_) => return Err(Error::Internal),
        };
        let record: Record<T> = serde_json::from_reader(file).map_err(|_| Error::Internal)?;
        if record.workspace != self.workspace || record.revision == 0 {
            return Err(Error::Internal);
        }
        Ok(record)
    }

    fn write<T: Serialize + DeserializeOwned>(
        &self,
        kind: &str,
        expected: &str,
        value: Option<T>,
    ) -> Result<String, Error> {
        let _guard = WRITE.lock().map_err(|_| Error::Internal)?;
        let old = self.read::<T>(kind)?;
        if expected != old.revision.to_string() {
            return Err(Error::StaleParent);
        }
        if old.value.is_none() && value.is_none() {
            return Err(Error::BadQuery);
        }
        let revision = old.revision.checked_add(1).ok_or(Error::Internal)?;
        let record = Record {
            workspace: self.workspace.clone(),
            revision,
            value,
        };
        let path = self.path(kind);
        let temp = path.with_extension("pending");
        match fs::remove_file(&temp) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(Error::Internal),
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&temp).map_err(|_| Error::Internal)?;
        let result = (|| {
            serde_json::to_writer(&file, &record).map_err(|_| Error::Internal)?;
            file.sync_all().map_err(|_| Error::Internal)?;
            drop(file);
            fs::rename(&temp, path).map_err(|_| Error::Internal)?;
            #[cfg(unix)]
            File::open(&self.dir)
                .and_then(|f| f.sync_all())
                .map_err(|_| Error::Internal)?;
            Ok(revision.to_string())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub inputs: Inputs,
    /// Server-issued repository identities mapped to approved canonical roots.
    pub repositories: BTreeMap<String, PathBuf>,
}

impl Configuration {
    fn validate(&self,workspace:&str,authorized:&BTreeMap<String,PathBuf>)->Result<(),Error>{
        if self.inputs.workspace!=workspace{return Err(Error::Forbidden)}
        self.inputs.validate().map_err(|_|Error::BadQuery)?;
        let mounts=std::iter::once(&self.inputs.root).chain(self.inputs.dependencies.values());
        let mut used=BTreeMap::new();
        for mount in mounts{
            let root=authorized.get(&mount.repository).ok_or(Error::Forbidden)?;
            if !root.is_dir()||root.canonicalize().map_err(|_|Error::Forbidden)?!=*root{
                return Err(Error::Forbidden)
            }
            used.insert(mount.repository.clone(),root.clone());
        }
        if used!=self.repositories{return Err(Error::Forbidden)}
        Ok(())
    }
}

impl Admin {
    /// Missing registrations are returned as a versioned tombstone so an
    /// old editor cannot resurrect a deleted workspace with revision zero.
    pub fn configuration(
        &self,
        scope: &Scope<'_>,
    ) -> Result<(String, Option<Configuration>), Error> {
        self.authorize(scope, scope.workspace)?;
        let record = self.read("workspace")?;
        Ok((record.revision.to_string(), record.value))
    }

    pub fn workspace(
        &self,
        scope: &Scope<'_>,
        input: LocalInput,
        handles: &mut impl Handles<Configuration>,
        authorized: &BTreeMap<String, PathBuf>,
    ) -> Result<LocalOutput, Error> {
        match input {
            LocalInput::WorkspaceGet { workspace } => {
                self.authorize(scope, &workspace)?;
                let (revision, config) = self.configuration(scope)?;
                let configuration = match config {
                    Some(value) => {
                        value.validate(&workspace,authorized)?;
                        handles.issue(scope,value)?
                    }
                    None => "absent".to_owned(),
                };
                Ok(LocalOutput::WorkspaceGet {
                    revision,
                    configuration,
                })
            }
            LocalInput::WorkspaceSave {
                workspace,
                revision,
                configuration,
            } => {
                self.authorize(scope, &workspace)?;
                let config = handles.resolve(scope, &configuration)?;
                config.validate(&workspace,authorized)?;
                Ok(LocalOutput::WorkspaceSave {
                    revision: self.write("workspace", &revision, Some(config))?,
                })
            }
            LocalInput::WorkspaceRemove {
                workspace,
                revision,
            } => {
                self.authorize(scope, &workspace)?;
                self.write::<Configuration>("workspace", &revision, None)?;
                Ok(LocalOutput::WorkspaceRemove { removed: true })
            }
            _ => Err(Error::BadQuery),
        }
    }
}

pub mod build;
pub mod resources;
#[cfg(any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64")))]
pub mod session;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::BTreeSet,
        sync::atomic::{AtomicUsize, Ordering},
    };
    use triai_core::workspace::{Mount, Selection};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "tri-admin-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    struct Handle<T>(T);
    impl<T: Clone> Handles<T> for Handle<T> {
        fn resolve(&self, _: &Scope<'_>, handle: &str) -> Result<T, Error> {
            if handle != "staged" {
                return Err(Error::Forbidden);
            }
            Ok(self.0.clone())
        }
        fn issue(&mut self, _: &Scope<'_>, value: T) -> Result<String, Error> {
            self.0 = value;
            Ok("staged".into())
        }
    }
    #[test]
    fn revision_guard_survives_reopen_and_removal() {
        let dir = Temp::new();
        let root = dir.0.join("repo");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("file"), "source").unwrap();
        let authorized = BTreeMap::from([("repo".into(), root.clone())]);
        let mount = Mount {
            repository: "repo".into(),
            selection: Selection::Branch("main".into()),
        };
        let inputs = Inputs {
            workspace: "a".into(),
            root: mount.clone(),
            dependencies: BTreeMap::from([(
                "slot".into(),
                Mount {
                    selection: Selection::Branch("dev".into()),
                    ..mount
                },
            )]),
            configuration: vec![1],
            producer: "p".into(),
            coverage: vec![2],
        };
        let mut staged = Handle(Configuration {
            inputs,
            repositories: authorized.clone(),
        });
        let scope = Scope {
            workspace: "a",
            permissions: &BTreeSet::from([Permission::Manage]),
        };
        let save = || LocalInput::WorkspaceSave {
            workspace: "a".into(),
            revision: "0".into(),
            configuration: "staged".into(),
        };
        let admin = Admin::open(&dir.0, "a").unwrap();
        assert!(matches!(
            admin.workspace(&scope, save(), &mut staged, &BTreeMap::new()),
            Err(Error::Forbidden)
        ));
        admin
            .workspace(&scope, save(), &mut staged, &authorized)
            .unwrap();
        let reopened = Admin::open(&dir.0, "a").unwrap();
        assert_eq!(
            reopened.configuration(&scope).unwrap(),
            ("1".into(), Some(staged.0.clone()))
        );
        assert!(matches!(
            reopened.workspace(&scope, save(), &mut staged, &authorized),
            Err(Error::StaleParent)
        ));
        admin
            .workspace(
                &scope,
                LocalInput::WorkspaceRemove {
                    workspace: "a".into(),
                    revision: "1".into(),
                },
                &mut staged,
                &authorized,
            )
            .unwrap();
        assert_eq!(reopened.configuration(&scope).unwrap(), ("2".into(), None));
        assert_eq!(fs::read(root.join("file")).unwrap(), b"source");
        assert!(matches!(
            reopened.workspace(&scope, save(), &mut staged, &authorized),
            Err(Error::StaleParent)
        ));
    }

    #[test]
    fn preserve_valid_settings_and_export_only_counters() {
        use super::resources::{Metrics, Policy, Settings};
        let dir = Temp::new();
        let model = dir.0.join("secret-token");
        fs::write(&model, "classified source").unwrap();
        let policy = Policy {
            directories: BTreeSet::from([dir.0.clone()]),
            models: BTreeSet::from([model.clone()]),
            occupied_bytes: 10,
            maximum_bytes: 100,
            max_parallelism: 4,
        };
        let settings = Settings {
            directory: dir.0.clone(),
            capacity_bytes: 50,
            parallelism: 2,
            model: Some(model),
        };
        let mut handle = Handle(settings.clone());
        let scope = Scope {
            workspace: "secret-workspace",
            permissions: &BTreeSet::from([Permission::Manage]),
        };
        let save = |revision: &str| LocalInput::SettingsSave {
            workspace: scope.workspace.into(),
            revision: revision.into(),
            settings: "staged".into(),
        };
        let admin = Admin::open(&dir.0, scope.workspace).unwrap();
        admin
            .settings(&scope, save("0"), &mut handle, &policy, Metrics::default())
            .unwrap();
        for bad in [
            Settings {
                parallelism: 5,
                ..settings.clone()
            },
            Settings {
                capacity_bytes: 9,
                ..settings.clone()
            },
            Settings {
                directory: dir.0.join("unknown"),
                ..settings.clone()
            },
            Settings {
                model: Some(dir.0.clone()),
                ..settings.clone()
            },
        ] {
            handle.0 = bad;
            assert!(
                admin
                    .settings(&scope, save("1"), &mut handle, &policy, Metrics::default())
                    .is_err()
            );
        }
        let reopened = Admin::open(&dir.0, scope.workspace).unwrap();
        assert_eq!(
            reopened.resources(&scope, &policy).unwrap(),
            ("1".into(), Some(settings))
        );
        let LocalOutput::Diagnostics { report } = reopened
            .settings(
                &scope,
                LocalInput::Diagnostics {
                    workspace: scope.workspace.into(),
                },
                &mut handle,
                &policy,
                Metrics::default(),
            )
            .unwrap()
        else {
            panic!()
        };
        assert!(
            !report.contains("secret")
                && !report.contains("classified")
                && !report.contains("tri-admin")
        );
        assert!(report.contains("capacity_bytes"));
    }
}
