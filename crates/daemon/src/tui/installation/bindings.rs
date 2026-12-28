//! Optional per-member desktop-bindings.json. A desktop digest, a sync grant
//! or a TUI manifest alone is never enough to mint a manager connection.
use super::{Authorization, DENIED, Error, FleetPolicy, Installation, Registry, canonical, present,
    private_directory, private_file, stamp, uid};
use crate::{
    access::{Authority, Policy, Role},
    admin::{Admin, resources},
    protocol::{Permission, Scope},
    repository_sync::{bindings::Catalog, port::editor::Grant},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, os::unix::fs::MetadataExt, path::Path, sync::Arc};
use triai_core::{plan::Plan, session::Sessions, workspace::Selection};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    schema: String,
    workspace: String,
    repository: String,
    manage_bindings: bool,
    registry_sha256: String,
    installation_sha256: String,
    recipes: Vec<Pair>,
}

#[derive(Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
struct Pair {
    profile: String,
    dependencies: String,
}

fn identity(path:&Path)->Result<(u64,u64),Error> {
    canonical(path)?;
    let m=path.symlink_metadata().map_err(|_|DENIED)?;
    if !m.is_dir() {return Err(DENIED)}
    Ok((m.dev(),m.ino()))
}

fn catalog(registry:&Registry, pairs:Vec<Pair>, coverage:&[u8])->Result<Catalog,Error> {
    if !(1..=128).contains(&pairs.len()) {return Err(DENIED)}
    let mut selected=BTreeSet::new();
    for pair in pairs {
        if !selected.insert(pair) {return Err(DENIED)}
    }
    let mut catalog=Catalog::default();
    for recipe in registry.recipes() {
        if !selected.remove(&Pair{profile:recipe.profile.clone(),dependencies:recipe.dependencies}) {continue}
        let inputs=recipe.inputs;
        if inputs.producer!="git-syntax/1" || inputs.coverage!=coverage
            || inputs.dependencies.len()>=128 || inputs.dependencies.contains_key("root")
            || catalog.approved.first().is_some_and(|base|
                base.dependencies.len()!=inputs.dependencies.len() ||
                inputs.dependencies.iter().any(|(slot,m)|base.dependencies.get(slot)
                    .is_none_or(|before|before.repository!=m.repository))) {
            return Err(DENIED);
        }
        if catalog.profiles.insert(recipe.profile,inputs.configuration.clone())
            .is_some_and(|old|old!=inputs.configuration) {return Err(DENIED)}
        for mount in std::iter::once(&inputs.root).chain(inputs.dependencies.values()) {
            let Selection::Branch(name)=&mount.selection else {return Err(DENIED)};
            catalog.branches.entry(mount.repository.clone()).or_default().insert(name.clone());
        }
        catalog.approved.push(inputs);
    }
    if !selected.is_empty() || catalog.branches.values().map(BTreeSet::len).sum::<usize>()>512 ||
        catalog.profiles.values().collect::<BTreeSet<_>>().len()!=catalog.profiles.len() {
        return Err(DENIED);
    }
    Ok(catalog)
}

pub(super) fn load(root:&Path,workspace:&str,repository:&str,fleet:Option<Arc<FleetPolicy>>)
    ->Result<Option<Grant>,Error> {
    let dir=match &fleet {Some(p)=>p.member(repository)?,None=>root.to_owned()};
    let file=dir.join("desktop-bindings.json");
    if !present(&file)? {return Ok(None)}
    let directory=private_directory(&dir)?;
    let marker=stamp(&file)?;
    let bytes=private_file(&file)?;
    let approval:Approval=serde_json::from_slice(&bytes).map_err(|_|DENIED)?;
    let path=dir.join("registry.json");
    let manifest=dir.join("tui-install.json");
    let registration=private_file(&path)?;
    let installed=private_file(&manifest)?;
    if approval.schema!="triai-desktop-bindings/1" || !approval.manage_bindings
        || approval.workspace!=workspace || approval.repository!=repository
        || approval.registry_sha256!=format!("{:x}",Sha256::digest(&registration))
        || approval.installation_sha256!=format!("{:x}",Sha256::digest(&installed)) {return Err(DENIED)}
    let registry=Registry::load(&path)?;
    registry.authorize_sync(&path)?;
    registry.authorize(&path)?;
    let install:Installation=serde_json::from_slice(&installed).map_err(|_|DENIED)?;
    if registry.workspace()!=workspace || registry.repository()!=repository
        || install.workspace!=workspace || install.repository!=repository
        || install.schema!="triai-tui-install/1" {return Err(DENIED)}
    let catalog=catalog(&registry,approval.recipes,&Sha256::digest(&installed))?;
    let mut roots=BTreeMap::new();
    let mut pinned=Vec::new();
    for source in install.sources {
        if !catalog.branches.contains_key(&source.repository) {continue}
        let path=source.path;
        if path.starts_with(root) || root.starts_with(&path)
            || roots.insert(source.repository,path.clone()).is_some() {return Err(DENIED)}
        pinned.push((identity(&path)?,path));
    }
    if roots.len()!=catalog.branches.len() {return Err(DENIED)}
    let live:Authorization=Arc::new(move||{
        if let Some(policy)=&fleet {policy.check()?;}
        if private_directory(&dir)?!=directory || stamp(&file)?!=marker || private_file(&file)?!=bytes
            || private_file(&path)?!=registration || private_file(&manifest)?!=installed
            || pinned.iter().any(|(id,path)|identity(path).as_ref()!=Ok(id)) {return Err(DENIED)}
        Ok(())
    });
    live()?;
    // Do not initialize an absent or removed workspace, even with an editor grant.
    let scope=Scope{workspace,permissions:&BTreeSet::from([Permission::Manage])};
    let (_,registered)=Admin::open(root,workspace)?.configuration(&scope)?;
    let current=registered.ok_or(DENIED)?;
    if current.repositories!=roots || !catalog.approved.contains(&current.inputs) {return Err(DENIED)}
    let mut authority=Authority::default();
    authority.register(uid(),workspace.to_owned(),Policy{role:Role::Manager,replay:false})?;
    let sessions=BTreeMap::from([(workspace.to_owned(),Sessions::default())]);
    let access=authority.open(uid(),Some(workspace),&sessions)?;
    let resources=resources::Policy{directories:BTreeSet::new(),models:BTreeSet::new(),
        occupied_bytes:0,maximum_bytes:0,max_parallelism:0};
    Ok(Some(Grant{access,resources,roots,catalog,authorize:live,
        plan:Arc::new(Plan::embedded().map_err(|_|Error::Internal)?)}))
}
