//! Connection-local editor for an existing registered branch workspace.
//! Never expose the admin configuration handle, repository roots or manifest bytes.
use super::{CoreSelection, Error, Mount, Request, Response, Selection, decimal, identity, oid};
use crate::admin::{Configuration, resources::Metrics, session::{Grants, Session}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::plan::Plan;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub profiles: BTreeMap<String, Vec<u8>>,
    pub branches: BTreeMap<String, BTreeSet<String>>,
    /// Exact approved combinations. Per-column choices alone confer no rights.
    pub approved: Vec<triai_core::workspace::Inputs>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Slot {
    slot: String,
    repository: String,
    branch: String,
    commit: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    workspace: String,
    repository: String,
    revision: String,
    profile: String,
    mounts: Vec<Slot>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Head {
    repository: String,
    branch: String,
    commit: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct View {
    revision: String,
    profile: String,
    profiles: Vec<String>,
    mounts: Vec<Slot>,
    refs: Vec<Head>,
}

fn branch(repo: &str, name: &str) -> Result<Mount, Error> {
    if !identity(repo) || name.chars().any(|c| matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')) {
        return Err(Error::BadFrame);
    }
    Selection::Branch(name.to_owned()).mount(repo).map_err(|_| Error::BadFrame)
}

fn slots(rows: &[Slot], repo: &str) -> bool {
    !rows.is_empty() && rows[0].slot == "root" && rows[0].repository == repo
        && rows.iter().map(|m| &m.slot).collect::<BTreeSet<_>>().len() == rows.len()
        && rows.iter().all(|m| identity(&m.slot) && oid(&m.commit) && branch(&m.repository,&m.branch).is_ok())
}

pub fn validate(req: &Request, workspace: &str, repository: &str) -> Result<(), Error> {
    if !req.valid_id() || !req.id.strip_prefix("binding-").is_some_and(|s|
        !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())) {
        return Err(Error::BadFrame);
    }
    if req.args["workspace"] != workspace || req.args["repository"] != repository {
        return Err(Error::Forbidden);
    }
    match req.op.as_str() {
        "binding_read" if req.args.as_object().is_some_and(|m| m.len()==2) => Ok(()),
        "binding_save" => {
            let save: Save = serde_json::from_value(req.args.clone()).map_err(|_| Error::BadFrame)?;
            if save.workspace != workspace || save.repository != repository || !identity(&save.profile)
                || decimal(&save.revision).is_none() || !slots(&save.mounts, repository) {
                return Err(Error::BadFrame);
            }
            Ok(())
        }
        _ => Err(Error::BadFrame),
    }
}

pub fn validate_result(req: &Request, value: &Value) -> Result<(), Error> {
    let view: View = serde_json::from_value(value.clone()).map_err(|_|Error::BadFrame)?;
    let repo = req.args["repository"].as_str().ok_or(Error::BadFrame)?;
    let revision = decimal(&view.revision).ok_or(Error::BadFrame)?;
    if revision == 0 || !slots(&view.mounts,repo) || !view.profiles.contains(&view.profile)
        || view.profiles.len()>128 || !view.profiles.iter().all(|p| identity(p))
        || !view.profiles.windows(2).all(|p| p[0]<p[1]) {
        return Err(Error::BadFrame);
    }
    // Bound each repository's branch list independently. Index it once rather
    // than walking every reference for each mounted dependency.
    let mut refs: BTreeMap<&str, BTreeMap<&str, &str>> = view.mounts.iter()
        .map(|m| (m.repository.as_str(), BTreeMap::new())).collect();
    for h in &view.refs {
        let branches = refs.get_mut(h.repository.as_str()).ok_or(Error::BadFrame)?;
        if !oid(&h.commit) || branch(&h.repository,&h.branch).is_err()
            || branches.len() >= 512 || branches.insert(&h.branch, &h.commit).is_some() {
            return Err(Error::BadFrame);
        }
    }
    if !view.mounts.iter().all(|m| refs.get(m.repository.as_str())
        .and_then(|branches| branches.get(m.branch.as_str())).copied() == Some(m.commit.as_str())) {
        return Err(Error::BadFrame);
    }
    if req.op=="binding_save" {
        let save: Save = serde_json::from_value(req.args.clone()).map_err(|_|Error::BadFrame)?;
        if decimal(&save.revision).and_then(|n| n.checked_add(1))!=Some(revision)
            || save.profile!=view.profile || save.mounts!=view.mounts {
            return Err(Error::BadFrame);
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Editor {
    last: Option<(View, Catalog, Configuration)>,
}

fn invoke(session: &mut Session, plan: &Plan, grants: &Grants<'_>, id: &str, op: &str, args: Value) -> Result<Value,Error> {
    let req = Request { id: id.into(), op: op.into(), args };
    let checked = session.admit(req, plan)?;
    let current = Grants { repositories: grants.repositories, resources: grants.resources };
    match session.execute(&checked,plan,current,Metrics::default())? {
        Response::Success{result,..} => Ok(result),
        Response::Failure{error,..} => Err(error),
    }
}

impl Editor {
    /// Resolve only through a host-owned commit verifier bound to these grants.
    /// The admin CAS protects the configuration. Git branches remain moving refs.
    #[allow(clippy::too_many_arguments)]
    pub fn handle(&mut self, req: &Request, workspace: &str, repository: &str,
        session: &mut Session, plan: &Plan, grants: Grants<'_>, catalog: &Catalog,
        mut resolve: impl FnMut(&Mount)->Result<String,Error>) -> Result<Value,Error> {
        validate(req,workspace,repository)?;
        let saving = req.op=="binding_save";
        let result=invoke(session,plan,&grants,&req.id,"workspace_get",json!({"workspace":workspace}))?;
        let revision=result["revision"].as_str().ok_or(Error::BadFrame)?.to_owned();
        let handle=result["configuration"].as_str().ok_or(Error::BadFrame)?;
        if handle=="absent" {return Err(if saving {Error::StaleParent} else {Error::NoRelease})}
        let mut config=session.workspace_selection(handle,grants.repositories)?;
        if config.inputs.root.repository!=repository || !catalog.approved.contains(&config.inputs) {
            return Err(Error::Forbidden);
        }
        if saving && self.last.as_ref().is_none_or(|(v,c,old)|
            v.revision!=revision || req.args["revision"]!=revision || c!=catalog || old!=&config) {
            return Err(Error::StaleParent);
        }
        let mut profiles=catalog.profiles.iter().filter(|(_,bytes)| **bytes==config.inputs.configuration);
        let (profile,_) = profiles.next().ok_or(Error::Forbidden)?;
        if profiles.next().is_some() || catalog.profiles.len()>128 || catalog.profiles.values().any(Vec::is_empty)
            || catalog.profiles.values().collect::<BTreeSet<_>>().len()!=catalog.profiles.len() {
            return Err(Error::BadQuery);
        }
        let mut refs=Vec::new();
        for repo in config.repositories.keys() {
            let branches = catalog.branches.get(repo).ok_or(Error::Forbidden)?;
            if branches.len() > 512 { return Err(Error::BadQuery); }
            for name in branches {
                let mount=branch(repo,name)?;
                let commit=resolve(&mount).map_err(|e| match e {
                    Error::BadSource | Error::NoRelease if saving => Error::StaleParent, other => other,
                })?;
                refs.push(Head{repository:repo.clone(),branch:name.clone(),commit});
            }
        }
        let mut mounts=Vec::new();
        for (slot,m) in std::iter::once(("root",&config.inputs.root))
            .chain(config.inputs.dependencies.iter().map(|(k,m)|(k.as_str(),m))) {
            let CoreSelection::Branch(name)=&m.selection else {return Err(Error::BadQuery)};
            let head=refs.iter().find(|h| h.repository==m.repository && h.branch==*name).ok_or(Error::Forbidden)?;
            mounts.push(Slot{slot:slot.into(),repository:m.repository.clone(),branch:name.clone(),commit:head.commit.clone()});
        }
        let mut view=View{revision,profile:profile.clone(),profiles:catalog.profiles.keys().cloned().collect(),mounts,refs};
        if saving {
            let save: Save=serde_json::from_value(req.args.clone()).map_err(|_|Error::BadFrame)?;
            let (prior,_,_)=self.last.as_ref().ok_or(Error::StaleParent)?;
            if prior.mounts!=view.mounts || save.mounts.len()!=view.mounts.len() {return Err(Error::StaleParent)}
            config.inputs.configuration=catalog.profiles.get(&save.profile).ok_or(Error::Forbidden)?.clone();
            for (target,old) in save.mounts.iter().zip(&view.mounts) {
                if target.slot!=old.slot || target.repository!=old.repository {return Err(Error::Forbidden)}
                if !prior.refs.iter().any(|h| h.repository==target.repository && h.branch==target.branch && h.commit==target.commit) {
                    return Err(Error::StaleParent);
                }
                let m=branch(&target.repository,&target.branch)?;
                if target.slot=="root" {config.inputs.root=m}
                else {*config.inputs.dependencies.get_mut(&target.slot).ok_or(Error::Forbidden)?=m}
            }
            if !catalog.approved.contains(&config.inputs) {return Err(Error::BadQuery)}
            view.mounts=save.mounts;
            view.profile=save.profile;
            view.revision=decimal(&view.revision).and_then(|n|n.checked_add(1)).ok_or(Error::Internal)?.to_string();
        }
        let out=serde_json::to_value(&view).map_err(|_|Error::Internal)?;
        validate_result(req,&out).map_err(|e| if saving {Error::StaleParent} else {e})?;
        if saving {
            let token=session.stage_workspace(config.clone())?;
            // Recheck every selected head immediately before the workspace CAS.
            for m in &view.mounts {
                match resolve(&branch(&m.repository,&m.branch)?) {
                    Ok(commit) if commit==m.commit => (),
                    Ok(_) | Err(Error::BadSource | Error::NoRelease) => return Err(Error::StaleParent),
                    Err(e) => return Err(e),
                }
            }
            let saved=invoke(session,plan,&grants,&req.id,"workspace_save",
                json!({"workspace":workspace,"configuration":token,"revision":req.args["revision"]}))?;
            if saved["revision"]!=view.revision {self.last=None; return Err(Error::BadFrame)}
        }
        self.last=Some((view,catalog.clone(),config));
        Ok(out)
    }
}
