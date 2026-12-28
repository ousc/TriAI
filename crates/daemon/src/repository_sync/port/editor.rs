//! A grant is consumed by exactly one managed window. Only the trusted
//! launcher supplies paths, configuration bytes and the manager identity.
use crate::{
    admin::{Admin, resources::Policy, session::{Grants,Session}},
    access::Access, coverage::Caller, protocol::Error,
    repository_sync::{bindings::{Catalog,Editor}, driver::Authorization},
};
use std::{collections::BTreeMap,path::PathBuf,sync::{Arc,Mutex}};
use triai_analysis::git::repository::Registry;
use triai_core::plan::Plan;

pub struct Grant {
    pub access: Access,
    pub plan: Arc<Plan>,
    pub resources: Policy,
    pub roots: BTreeMap<String,PathBuf>,
    pub catalog: Catalog,
    pub authorize: Authorization,
}

impl Grant {
    pub(crate) fn bind(self, root:&std::path::Path, workspace:&str, repository:&str)
        ->Result<super::SourceReader,Error> {
        let Self{access,plan,resources,roots,catalog,authorize}=self;
        authorize()?;
        if access.workspace()!=workspace || !roots.contains_key(repository)
            || !catalog.branches.keys().all(|name|roots.contains_key(name))
        {return Err(Error::Forbidden)}
        let mut git=Registry::default();
        for (name,path) in &roots {
            if !path.is_absolute() || path.canonicalize().as_ref().ok()!=Some(path) {
                return Err(Error::Forbidden);
            }
            git.grant(name,path).map_err(|_|Error::Forbidden)?;
        }
        let session=Session::new(Admin::open(root,workspace)?,access,
            Caller::Desktop("repositories"),&plan)?;
        let state=Mutex::new((session,Editor::default()));
        let workspace=workspace.to_owned();
        let repository=repository.to_owned();
        Ok(Arc::new(move|request|{
            let mut lock=state.lock().map_err(|_|Error::Internal)?;
            let (session,editor)=&mut *lock;
            authorize()?;
            let grants=Grants{repositories:&roots,resources:&resources};
            let result=editor.handle(request,&workspace,&repository,session,&plan,grants,
                &catalog,|mount|{
                    authorize()?;
                    let root=roots.get(&mount.repository).ok_or(Error::Forbidden)?;
                    if root.canonicalize().as_ref().ok()!=Some(root){return Err(Error::Forbidden)}
                    git.resolve(mount).map(|r|r.commit).map_err(|_|Error::BadSource)
                })?;
            authorize()?;
            Ok(result)
        }))
    }
}
