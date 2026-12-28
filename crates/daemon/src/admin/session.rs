//! Connection-local administration for an authenticated desktop page. A
//! trusted host supplies the page, picker values, current grants and counters.
//! Neither file paths nor authority are decoded from a request.
use super::{
    Admin,Configuration,Handles,
    resources::{Metrics,Policy,Settings},
};
use crate::{
    access::{Access,Checked},coverage::Caller,
    protocol::{Error,Request,Response,Scope,local::LocalInput},
};
use serde_json::json;
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,VecDeque},fs::File,path::PathBuf};
use triai_core::plan::Plan;

#[cfg(unix)]
fn picker_nonce() -> Result<[u8; 32], Error> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| Error::Internal)?;
    Ok(bytes)
}

#[cfg(windows)]
fn picker_nonce() -> Result<[u8; 32], Error> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(provider: *mut std::ffi::c_void, bytes: *mut u8, len: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut bytes = [0u8; 32];
    // SAFETY: The system RNG uses a null provider and writes only to this
    // fixed buffer for the duration of the synchronous call.
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    if status != 0 { return Err(Error::Internal); }
    Ok(bytes)
}

pub struct Grants<'a>{
    pub repositories:&'a BTreeMap<String,PathBuf>,
    pub resources:&'a Policy,
}

struct Picker<T>{
    entries:VecDeque<(String,T)>,
}
impl<T:Clone+Eq> Handles<T> for Picker<T>{
    fn resolve(&self,_:&Scope<'_>,handle:&str)->Result<T,Error>{
        self.entries.iter().find(|(token,_)|token==handle)
            .map(|(_,value)|value.clone()).ok_or(Error::Forbidden)
    }
    fn issue(&mut self,_:&Scope<'_>,value:T)->Result<String,Error>{
        if let Some((token,_))=self.entries.iter().find(|(_,entry)|entry==&value){
            return Ok(token.clone())
        }
        let token=format!("{:x}",Sha256::digest(picker_nonce()?));
        if self.entries.iter().any(|(prior,_)| prior == &token) { return Err(Error::Internal); }
        // Bound staged values per connection. Older tickets fail closed.
        if self.entries.len()==64{self.entries.pop_front();}
        self.entries.push_back((token.clone(),value));
        Ok(token)
    }
}

pub struct Session{
    admin:Admin,
    #[cfg(windows)]
    _directories: Vec<File>,
    access:Access,
    page:Caller,
    picker_grant:Checked,
    configurations:Picker<Configuration>,
    settings:Picker<Settings>,
}

impl Session{
    pub fn new(admin:Admin,access:Access,page:Caller,plan:&Plan)->Result<Self,Error>{
        if access.workspace()!=admin.workspace{return Err(Error::Forbidden)}
        let op=match page{
            Caller::Desktop("repositories")=>"workspace_get",
            Caller::Desktop("settings")=>"settings_get",
            _=>return Err(Error::Forbidden),
        };
        // Only manager connections may receive a picker capability.
        let gate=Request{id:"picker".into(),op:op.into(),args:json!({"workspace":admin.workspace})};
        let picker_grant=access.admit(gate,|_,_|false,plan)?;
        #[cfg(windows)]
        let _directories = crate::windows_policy::pin_parent(&admin.dir)?;
        Ok(Self{admin,access,page,picker_grant,
            #[cfg(windows)]
            _directories,
            configurations:Picker{entries:VecDeque::new()},settings:Picker{entries:VecDeque::new()}})
    }

    pub fn stage_workspace(&mut self,configuration:Configuration)->Result<String,Error>{
        if self.page!=Caller::Desktop("repositories")||configuration.inputs.workspace!=self.admin.workspace{
            return Err(Error::Forbidden)
        }
        self.access.checked(&self.picker_grant,|_,scope,_|self.configurations.issue(&scope,configuration))
    }

    pub fn stage_settings(&mut self,settings:Settings)->Result<String,Error>{
        if self.page!=Caller::Desktop("settings"){return Err(Error::Forbidden)}
        self.access.checked(&self.picker_grant,|_,scope,_|self.settings.issue(&scope,settings))
    }

    /// Resolve only for the trusted editor belonging to this same connection.
    /// Recheck current roots or model grants even for previously issued tokens.
    pub fn workspace_selection(&self,handle:&str,authorized:&BTreeMap<String,PathBuf>)->Result<Configuration,Error>{
        let config=self.access.checked(&self.picker_grant,|_,scope,_|self.configurations.resolve(&scope,handle))?;
        config.validate(self.access.workspace(),authorized)?;
        Ok(config)
    }

    pub fn resource_selection(&self,handle:&str,policy:&Policy)->Result<Settings,Error>{
        let value=self.access.checked(&self.picker_grant,|_,scope,_|self.settings.resolve(&scope,handle))?;
        value.validate(policy)?;
        Ok(value)
    }

    fn allowed(&self,op:&str)->Result<(),Error>{
        if matches!((self.page,op),
            (Caller::Desktop("repositories"),"workspace_get"|"workspace_save"|"workspace_remove")|
            (Caller::Desktop("settings"),"settings_get"|"settings_save"|"diagnostics")){
            Ok(())
        }else{Err(Error::Forbidden)}
    }

    pub fn admit(&self,request:Request,plan:&Plan)->Result<Checked,Error>{
        self.allowed(&request.op)?;
        self.access.admit(request,|_,_|false,plan)
    }

    /// The connection owner exclusively serializes execution and revocation.
    /// Supply fresh grants at execution, including for already admitted work.
    pub fn execute(&mut self,checked:&Checked,plan:&Plan,grants:Grants<'_>,metrics:Metrics)->Result<Response,Error>{
        let (input,rights)=self.access.checked(checked,|_,scope,req|{
            self.allowed(&req.op)?;
            Ok((req.local_input(&scope,|_,_|false,plan)?,scope.permissions.clone()))
        })?;
        let scope=Scope{workspace:self.access.workspace(),permissions:&rights};
        let out=match input{
            LocalInput::WorkspaceGet{..}|LocalInput::WorkspaceSave{..}|LocalInput::WorkspaceRemove{..}=>
                self.admin.workspace(&scope,input,&mut self.configurations,grants.repositories)?,
            LocalInput::SettingsGet{..}|LocalInput::SettingsSave{..}|LocalInput::Diagnostics{..}=>
                self.admin.settings(&scope,input,&mut self.settings,grants.resources,metrics)?,
            _=>return Err(Error::Forbidden),
        };
        self.access.checked(checked,|_,_,req|{
            let mut value=serde_json::to_value(out).map_err(|_|Error::BadFrame)?;
            if value["op"]!=req.op{return Err(Error::BadFrame)}
            let result=value["data"].take();
            req.local_reply(Response::Success{id:req.id.clone(),result:result.clone()})?;
            Ok(Response::Success{id:req.id.clone(),result})
        })
    }

    pub fn revoke(&mut self){
        self.access.revoke();
        self.configurations.entries.clear();
        self.settings.entries.clear();
    }
}

#[cfg(all(test,unix))]
mod tests;
