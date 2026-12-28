//! A single desktop child, a single registered repository, no listener.
//! The host reloads its own grant before dispatch and before returning data.
//! The inherited descriptor is a locator. Kernel credentials on every read
//! and the still-running pinned executable identify the authorized child.
pub type SourceReader=std::sync::Arc<dyn Fn(&crate::protocol::Request)
    ->Result<serde_json::Value,crate::protocol::Error>+Send+Sync>;
pub type DirectoryReader=SourceReader;
pub type PublicationReader=SourceReader;
/// A trusted desktop registration. Never accepted over the wire.
#[derive(Clone,Eq,PartialEq)]
pub struct DesktopGrant{
    pub workspace:String,
    pub repository:String,
    pub profiles:std::collections::BTreeSet<String>,
    pub dependencies:std::collections::BTreeSet<String>,
    /// Lowercase SHA-256 of the explicitly approved desktop binary.
    pub desktop_sha256:String,
}

pub mod search;
#[cfg(all(target_os="linux",feature="repository-sync"))]
pub mod editor;

#[cfg(target_os="linux")]
pub use linux::{Client,Server};
#[cfg(target_os="linux")]
pub(crate) use linux::{Sender,Task,credentials};
#[cfg(all(target_os="linux",feature="repository-sync"))]
pub(crate) use linux::DesktopIdentity;

#[cfg(target_os="linux")]
mod linux {
    use super::{SourceReader,DirectoryReader,PublicationReader};
    use base64::{Engine,engine::general_purpose::STANDARD};
    use serde_json::Value;
    use super::super::{Access,Backend,OP,Status,decimal,identity,oid,task_op};
    use crate::{
        coverage::Caller,
        protocol::{Error,Hello,MAX_FRAME,Permission,Request,Response,Scope,VERSION,local::{LocalInput,LocalOutput}},
        transport::{read_frame,write_frame},
    };
    use serde::{Deserialize,Serialize};
    use sha2::{Digest,Sha256};
    use std::{
        collections::BTreeSet,env,
        fs::{self,File,OpenOptions},io::{self,Read},
        mem::size_of_val,net::Shutdown,
        os::{fd::{AsRawFd,FromRawFd},unix::{fs::{MetadataExt,OpenOptionsExt},net::UnixStream,process::CommandExt}},
        path::Path,process::{Child,Command,Stdio},time::Duration,
    };

    const FD:&str="TRIAI_REPOSITORY_SYNC_FD";
    const WAIT:Duration=Duration::from_secs(30);

    #[derive(Clone,Copy)]
    pub(crate) enum Task { List,Events(u64),Cancel,Retry }

    // Only omission means "no outcome". An explicit null or an invalid
    // object must fail before any phase or sequence is accepted.
    fn task_outcome<'de,D:serde::Deserializer<'de>>(d:D)->Result<Option<crate::jobs::Outcome>,D::Error>{
        crate::jobs::Outcome::deserialize(d).map(Some)
    }

    impl Task{
        pub(crate) fn check(input:&LocalInput,bound:&str)->Result<Self,Error>{
            let (workspace,id,kind)=match input{
                LocalInput::Jobs{workspace}=>(workspace,None,Self::List),
                LocalInput::JobEvents{workspace,job_id,after}=>{
                    let n=decimal(after).ok_or(Error::BadCursor)?;
                    (workspace,Some(job_id),Self::Events(n))
                }
                LocalInput::JobCancel{workspace,job_id}=>(workspace,Some(job_id),Self::Cancel),
                LocalInput::JobRetry{workspace,job_id}=>(workspace,Some(job_id),Self::Retry),
                _=>return Err(Error::Forbidden),
            };
            if workspace!=bound{return Err(Error::Forbidden)}
            if id.is_some_and(|id|!identity(id)){return Err(Error::BadQuery)}
            Ok(kind)
        }
        fn verify(self,out:&LocalOutput)->Result<(),Error>{
            self.verify_reply(out,false)
        }

        pub(crate) fn verify_tui(self,out:&LocalOutput)->Result<(),Error>{
            self.verify_reply(out,true)
        }

        fn verify_reply(self,out:&LocalOutput,terminal:bool)->Result<(),Error>{
            match (self,out){
                (Self::List,LocalOutput::Jobs{job_ids}) if job_ids.iter().all(|id|identity(id))
                    &&job_ids.iter().collect::<BTreeSet<_>>().len()==job_ids.len()=>Ok(()),
                (Self::Cancel,LocalOutput::JobCancel{..})=>Ok(()),
                (Self::Retry,LocalOutput::JobRetry{job_id}) if identity(job_id)=>Ok(()),
                (Self::Events(after),LocalOutput::JobEvents{sequence,events,gap})=>{
                    #[derive(Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct Event{
                        sequence:String,phase:String,reset:bool,revision:String,
                        #[serde(default,deserialize_with="task_outcome")]
                        outcome:Option<crate::jobs::Outcome>,
                    }
                    let last=decimal(sequence).ok_or(Error::BadFrame)?;
                    if last<after || (*gap && (events.len()!=1 || last==after))
                        || (!*gap && last-after!=events.len() as u64){return Err(Error::BadFrame)}
                    let mut revision=None;
                    let mut seen=BTreeSet::new();
                    for (offset,s) in events.iter().enumerate(){
                        let event:Event=serde_json::from_str(s).map_err(|_|Error::BadFrame)?;
                        if event.outcome.as_ref().is_some_and(|o|!terminal||!o.valid(&event.phase)){
                            return Err(Error::BadFrame)
                        }
                        let expected=if *gap{last}else{after+offset as u64+1};
                        let current=decimal(&event.revision).ok_or(Error::BadFrame)?;
                        if revision.replace(current).is_some_and(|previous|previous!=current){return Err(Error::BadFrame)}
                        if event.reset!=*gap || event.sequence!=expected.to_string()
                            || !matches!(event.phase.as_str(),"queued"|"capturing"|"analyzing"|"merging"|
                                "committing"|"indexing"|"completed"|"failed"|"cancelled"){
                            return Err(Error::BadFrame)
                        }
                        if (expected!=last&&matches!(event.phase.as_str(),"completed"|"failed"|"cancelled"))
                            || !seen.insert(event.phase){return Err(Error::BadFrame)}
                    }
                    Ok(())
                }
                _=>Err(Error::BadFrame),
            }
        }
    }

    use super::DesktopGrant;
    #[derive(Serialize,Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Binding{
        workspace:String,
        repository:String,
        #[serde(default,skip_serializing_if="std::ops::Not::not")]
        source:bool,
        #[serde(default,skip_serializing_if="std::ops::Not::not")]
        directory:bool,
        #[serde(default,skip_serializing_if="std::ops::Not::not")]
        publications:bool,
        #[serde(default,skip_serializing_if="std::ops::Not::not")]
        bindings:bool,
    }

    use super::super::bindings::validate as binding_request;
    fn binding_result(req:&Request,value:Value)->Result<Value,Error>{
        super::super::bindings::validate_result(req,&value)?;
        Ok(value)
    }

    const LIST_DIRECTORY:&str="list_directory";

    fn entry_name(name:&str)->bool{
        (1..=255).contains(&name.len()) && !matches!(name,"."|"..")
            && !name.chars().any(|c|c.is_control() || matches!(c,'/'|'\\'|':'))
    }

    fn cursor(value:&Value)->bool{
        value.is_null() || value.as_str().is_some_and(|s|s.len()==64 && oid(s))
    }

    fn publication_name(name:&str)->bool{
        !name.trim().is_empty() && !name.chars().any(char::is_control)
    }

    fn publication_op(op:&str)->bool{
        matches!(op,"overview"|"history"|"symbol"|"compare"|"review_queue"|"review_decide"|super::search::OP)
    }

    fn review_id(id:&str)->bool{
        id.len()==64 && oid(id)
    }

    fn publication_nat(value:&str)->bool{
        value=="0" || (!value.is_empty() && !value.starts_with('0') && value.bytes().all(|b|b.is_ascii_digit()))
    }

    fn publication_request(req:&Request,workspace:&str)->Result<(),Error>{
        if !publication_op(&req.op) || req.args["workspace"]!=workspace {
            return Err(Error::Forbidden)
        }
        if !req.valid_id() || !req.id.strip_prefix("publication-").is_some_and(|n|
            !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b|b.is_ascii_digit())){
            return Err(Error::BadQuery)
        }
        if req.op==super::search::OP{return super::search::parse(req,workspace).map(|_|())}
        let input=serde_json::from_value::<LocalInput>(serde_json::json!({"op":req.op,"data":req.args}))
            .map_err(|_|Error::BadQuery)?;
        match input{
            LocalInput::Overview{release,..} if publication_name(&release)=>Ok(()),
            LocalInput::Symbol{release,symbol,..}
                if publication_name(&release)&&symbol.len()<=128&&publication_nat(&symbol)=>Ok(()),
            LocalInput::Compare{release,other_release,..}
                if !publication_name(&release)||!publication_name(&other_release)=>Err(Error::BadQuery),
            LocalInput::ReviewDecide{release,revision,decision,..}
                if publication_name(&release)&&publication_name(&revision)
                    && decision.split_once(':').is_some_and(|(id,vote)|
                        review_id(id)&&matches!(vote,"confirm"|"reject"|"withdraw"))=>Ok(()),
            LocalInput::ReviewQueue{release,..} if !publication_name(&release)=>Err(Error::BadQuery),
            LocalInput::History{..}|LocalInput::Compare{..}|LocalInput::ReviewQueue{..}=>{
                if req.args.get("cursor").is_none_or(|v|!v.is_null()&&cursor(v)){Ok(())}
                else{Err(Error::BadCursor)}
            }
            _=>Err(Error::BadQuery),
        }
    }

    fn symbol_details(label:&str,location:&str)->Result<(),Error>{
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Location{file:String,start:String,end:String}
        let parts:Vec<String>=serde_json::from_str(label).map_err(|_|Error::BadFrame)?;
        let Location{file,start,end}=serde_json::from_str(location).map_err(|_|Error::BadFrame)?;
        if parts.is_empty() || triai_core::package::identity_key(&parts)!=label
            || !publication_nat(&file) || !publication_nat(&start) || !publication_nat(&end)
            || (start.len(),&start)>(end.len(),&end){
            return Err(Error::BadFrame)
        }
        Ok(())
    }

    fn comparison_rows(rows:&[String])->Result<(),Error>{
        // Keep duplicate fields visible to serde and reject positional structs.
        use serde::de::{MapAccess,Visitor,value::MapAccessDeserializer};
        struct Object<T>(T);
        impl<'de,T:Deserialize<'de>> Deserialize<'de> for Object<T>{
            fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
                struct Named<T>(std::marker::PhantomData<T>);
                impl<'de,T:Deserialize<'de>> Visitor<'de> for Named<T>{
                    type Value=Object<T>;
                    fn expecting(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
                        f.write_str("a JSON object")
                    }
                    fn visit_map<M:MapAccess<'de>>(self,map:M)->Result<Self::Value,M::Error>{
                        T::deserialize(MapAccessDeserializer::new(map)).map(Object)
                    }
                }
                d.deserialize_map(Named::<T>(std::marker::PhantomData))
            }
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Call{args:[String;3],honey_id:String}
        fn present_call<'de,D:serde::Deserializer<'de>>(d:D)->Result<Option<Call>,D::Error>{
            Object::<Call>::deserialize(d).map(|Object(call)|Some(call))
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Position{args:[String;2],honey_id:String}
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Anchors{before:Object<Position>,after:Object<Position>}
        fn present_anchors<'de,D:serde::Deserializer<'de>>(d:D)->Result<Option<Anchors>,D::Error>{
            Object::<Anchors>::deserialize(d).map(|Object(pair)|Some(pair))
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Row{
            relation:String,arguments_after_change:Vec<String>,
            #[serde(default,deserialize_with="present_call")]
            call:Option<Call>,
            #[serde(default,deserialize_with="present_anchors")]
            anchors:Option<Anchors>,
        }
        let mut seen=BTreeSet::new();
        for text in rows{
            let Object(row):Object<Row>=serde_json::from_str(text).map_err(|_|Error::BadFrame)?;
            let args=&row.arguments_after_change;
            let count=match row.relation.as_str(){
                "R49" if matches!(args.get(2).map(String::as_str),Some("0"|"1"))=>3,
                "R71"=>3,
                "R50"|"R83"=>2,
                "R53"|"R70"|"R84"|"R85"=>1,
                _=>return Err(Error::BadFrame),
            };
            if let Some(call)=row.call{
                if !matches!(row.relation.as_str(),"R53"|"R70"|"R71")
                    || !call.args.iter().all(|s|publication_nat(s))
                    || call.honey_id.len()!=64 || !oid(&call.honey_id){
                    return Err(Error::BadFrame)
                }
            }
            if let Some(pair)=row.anchors{
                if row.relation!="R49" || args.get(2).map(String::as_str)!=Some("1")
                    || args.get(1)!=Some(&pair.after.0.args[1]){
                    return Err(Error::BadFrame)
                }
                for position in [pair.before.0,pair.after.0]{
                    if !position.args.iter().all(|s|publication_nat(s))
                        || position.honey_id.len()!=64 || !oid(&position.honey_id){
                        return Err(Error::BadFrame)
                    }
                }
            }
            if args.len()!=count || !args.iter().all(|s|publication_nat(s))
                || !seen.insert((row.relation,row.arguments_after_change)){
                return Err(Error::BadFrame)
            }
        }
        Ok(())
    }

    fn review_rows(rows:&[String])->Result<(),Error>{
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Candidate{
            proposal:String,revision:String,fragment:String,claim:String,item:String,task:String,
            status:String,writable:bool,withdrawal:Option<String>,
        }
        let mut revision=None;
        let mut seen=BTreeSet::new();
        for text in rows{
            let row:Candidate=serde_json::from_str(text).map_err(|_|Error::BadFrame)?;
            if !review_id(&row.proposal) || !seen.insert(row.proposal)
                || [&row.revision,&row.fragment,&row.claim,&row.item,&row.task].iter().any(|s|!publication_name(s))
                || !matches!(row.status.as_str(),"pending"|"confirmed"|"rejected"|"conflict"|"withdrawn")
                || (row.status=="withdrawn" && row.withdrawal.is_none())
                || row.withdrawal.as_ref().is_some_and(|v|v.is_empty() || v.len()>128
                    || !v.bytes().all(|b|b.is_ascii_digit()) || (v.len()>1 && v.starts_with('0')))
                || (row.writable&&row.status!="pending")
                || revision.as_ref().is_some_and(|prior|prior!=&row.revision){
                return Err(Error::BadFrame)
            }
            revision=Some(row.revision);
        }
        Ok(())
    }

    fn publication_result(req:&Request,result:Value)->Result<Value,Error>{
        let output=serde_json::from_value::<LocalOutput>(serde_json::json!({"op":req.op,"data":result}))
            .map_err(|_|Error::BadFrame)?;
        match output{
            LocalOutput::ReviewDecide{job_id} if review_id(&job_id)=>{}
            LocalOutput::ReviewQueue{release,candidates,next_cursor} if req.args["release"]==release=>{
                if candidates.len()>10 || !result.get("next_cursor").is_some_and(cursor)
                    || (next_cursor.is_some() && (candidates.is_empty() || result["next_cursor"]==req.args["cursor"])){
                    return Err(Error::BadFrame)
                }
                review_rows(&candidates)?;
            }
            LocalOutput::Symbol{release,label,location} if req.args["release"]==release=>{
                symbol_details(&label,&location)?;
            }
            LocalOutput::Compare{release,other_release,differences,next_cursor}
                if req.args["release"]==release && req.args["other_release"]==other_release=>{
                if differences.len()>10 || !result.get("next_cursor").is_some_and(cursor)
                    || (next_cursor.is_some() && (differences.is_empty() || result["next_cursor"]==req.args["cursor"])){
                    return Err(Error::BadFrame)
                }
                comparison_rows(&differences)?;
            }
            LocalOutput::History{releases,next_cursor}=>{
                if !(1..=10).contains(&releases.len()) || !result.get("next_cursor").is_some_and(cursor)
                    || releases.iter().any(|s|!publication_name(s))
                    || releases.iter().collect::<BTreeSet<_>>().len()!=releases.len()
                    || (next_cursor.is_some() && result["next_cursor"]==req.args["cursor"]){
                    return Err(Error::BadFrame)
                }
            }
            LocalOutput::Overview{release,summary} if req.args["release"]==release=>{
                let data:Value=serde_json::from_str(&summary).map_err(|_|Error::BadFrame)?;
                let number=|key:&str|data[key].as_str().and_then(decimal).is_some();
                if data.as_object().is_none_or(|m|m.len()!=10 || !m.contains_key("target_generation"))
                    || !["active_release","rule_version"].iter().all(|&k|data[k].as_str().is_some_and(publication_name))
                    || !["published_generation","repositories","failures","candidates"].iter().all(|&k|number(k))
                    || !(data["target_generation"].is_null() || number("target_generation"))
                    || !data["pending"].is_boolean() || !data["index_ready"].is_boolean()
                    || !matches!(data["coverage"].as_str(),Some("unknown"|"partial"|"complete")){
                    return Err(Error::BadFrame)
                }
            }
            _=>return Err(Error::BadFrame),
        }
        Ok(result)
    }

    fn directory_request(req:&Request,workspace:&str,repository:&str)->Result<(),Error>{
        let args=&req.args;
        if req.op!=LIST_DIRECTORY || args["workspace"]!=workspace || args["repository"]!=repository{
            return Err(Error::Forbidden)
        }
        if !req.valid_id() || !req.id.strip_prefix("directory-").is_some_and(|n|
            (1..=118).contains(&n.len()) && !n.starts_with('0') && n.bytes().all(|b|b.is_ascii_digit()))
            || args.as_object().is_none_or(|m|m.len()!=5)
            || !args["release"].as_str().is_some_and(|s|!s.trim().is_empty()&&!s.chars().any(char::is_control))
            || !args["path"].as_str().is_some_and(|s|s.len()<=4096 && (s.is_empty()||s.split('/').all(entry_name)))
        {
            return Err(Error::BadQuery)
        }
        if !args.get("cursor").is_some_and(cursor){return Err(Error::BadCursor)}
        Ok(())
    }

    fn directory_result(req:&Request,result:Value)->Result<Value,Error>{
        if result.as_object().is_none_or(|m|m.len()!=7)
            || ["workspace","repository","release","path"].iter().any(|&k|result[k]!=req.args[k])
            || !result["commit"].as_str().is_some_and(oid)
            || !result.get("next").is_some_and(cursor)
        {
            return Err(Error::BadFrame)
        }
        let entries=result["entries"].as_array().ok_or(Error::BadFrame)?;
        if entries.len()>64 || (!result["next"].is_null() &&
            (entries.is_empty() || result["next"]==req.args["cursor"])){
            return Err(Error::BadFrame)
        }
        let path=req.args["path"].as_str().ok_or(Error::BadFrame)?;
        let prefix=path.len()+usize::from(!path.is_empty());
        let mut names=BTreeSet::new();
        for item in entries{
            let name=item["name"].as_str().ok_or(Error::BadFrame)?;
            if item.as_object().is_none_or(|m|m.len()!=2) || !item["directory"].is_boolean()
                || !entry_name(name) || prefix+name.len()>4096 || !names.insert(name){
                return Err(Error::BadFrame)
            }
        }
        Ok(result)
    }

    const CALL_SOURCE:&str="call_source";
    const MAX_SOURCE:usize=64*1024;

    fn source_request(req:&Request,workspace:&str,repository:&str)->Result<(),Error>{
        let a=&req.args;
        if req.op!=CALL_SOURCE||!req.valid_id()||a["workspace"]!=workspace||a["repository"]!=repository{
            return Err(Error::Forbidden)
        }
        let bound=|v:&Value|v.as_str().is_some_and(|s|!s.trim().is_empty()&&!s.chars().any(char::is_control));
        // Relation arguments are arbitrary precision naturals, not u64 offsets.
        let nat=|v:&Value|v.as_str().is_some_and(|s|s=="0"||
            (!s.is_empty()&&!s.starts_with('0')&&s.bytes().all(|b|b.is_ascii_digit())));
        if a.as_object().is_none_or(|m|m.len()!=5)||!bound(&a["release"])||!bound(&a["honey_id"])
            ||!a["args"].as_array().is_some_and(|xs|xs.len()==3&&xs.iter().all(nat)){
            return Err(Error::BadQuery)
        }
        Ok(())
    }

    fn source_result(req:&Request,result:Value)->Result<Value,Error>{
        if result.as_object().is_none_or(|m|m.len()!=7)
            || ["workspace","repository","release","honey_id","args"].iter().any(|&k|result[k]!=req.args[k]){
            return Err(Error::BadFrame)
        }
        let offset=result["offset"].as_str().and_then(decimal).ok_or(Error::BadFrame)?;
        let encoded=result["chunk"].as_str().filter(|s|s.len()<=MAX_SOURCE.div_ceil(3)*4).ok_or(Error::BadFrame)?;
        let bytes=STANDARD.decode(encoded).map_err(|_|Error::BadFrame)?;
        if bytes.is_empty()||bytes.len()>MAX_SOURCE||offset.checked_add(bytes.len() as u64).is_none(){
            return Err(Error::BadFrame)
        }
        Ok(result)
    }

    fn uid()->u32{rustix::process::geteuid().as_raw()}
    fn executable(path:&Path,grant:&DesktopGrant)->Result<File,Error>{
        if !path.is_absolute()||!identity(&grant.workspace)||!identity(&grant.repository)
            ||grant.profiles.iter().chain(&grant.dependencies).any(|v|!identity(v)){
            return Err(Error::Forbidden)
        }
        let mut file=OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK)
            .open(path).map_err(|_|Error::Forbidden)?;
        let m=file.metadata().map_err(|_|Error::Forbidden)?;
        if !m.is_file() || (m.uid()!=0&&m.uid()!=uid()) || m.mode()&0o6022!=0 || m.mode()&0o111==0{
            return Err(Error::Forbidden)
        }
        let mut hash=Sha256::new();
        io::copy(&mut file,&mut hash).map_err(|_|Error::Forbidden)?;
        if format!("{:x}",hash.finalize())!=grant.desktop_sha256{return Err(Error::Forbidden)}
        Ok(file)
    }

    pub(crate) fn credentials(socket:&UnixStream)->Result<(),Error>{
        let one:libc::c_int=1;
        // SAFETY: one is a live integer of the exact size advertised.
        let result=unsafe{libc::setsockopt(socket.as_raw_fd(),libc::SOL_SOCKET,libc::SO_PASSCRED,
            (&one as *const libc::c_int).cast(),size_of_val(&one) as libc::socklen_t)};
        if result!=0{return Err(Error::Forbidden)}
        socket.set_write_timeout(Some(WAIT)).map_err(|_|Error::Forbidden)
    }

    pub(crate) struct Sender<'a>{pub(crate) socket:&'a UnixStream,pub(crate) pid:u32}
    impl Read for Sender<'_>{
        fn read(&mut self,buf:&mut [u8])->io::Result<usize>{
            let mut data=libc::iovec{iov_base:buf.as_mut_ptr().cast(),iov_len:buf.len()};
            let mut control=[0usize;16];
            // SAFETY: msghdr starts with no addresses, then points to the
            // writable buffer and aligned ancillary storage for this call.
            unsafe{
                let mut msg:libc::msghdr=std::mem::zeroed();
                msg.msg_iov=&mut data;
                msg.msg_iovlen=1;
                msg.msg_control=control.as_mut_ptr().cast();
                msg.msg_controllen=size_of_val(&control) as _;
                let n=libc::recvmsg(self.socket.as_raw_fd(),&mut msg,libc::MSG_CMSG_CLOEXEC);
                if n<0{return Err(io::Error::last_os_error())}
                let mut matched=false;
                let mut bad=msg.msg_flags&(libc::MSG_TRUNC|libc::MSG_CTRUNC)!=0;
                let mut c=libc::CMSG_FIRSTHDR(&msg);
                while !c.is_null(){
                    // cmsg_len is socklen_t on musl and size_t on glibc.
                    #[allow(clippy::unnecessary_cast)]
                    let len=((*c).cmsg_len as usize).saturating_sub(libc::CMSG_LEN(0) as usize);
                    if (*c).cmsg_level==libc::SOL_SOCKET&&(*c).cmsg_type==libc::SCM_CREDENTIALS
                        &&len==size_of::<libc::ucred>()&&!matched{
                        let cred=libc::CMSG_DATA(c).cast::<libc::ucred>().read_unaligned();
                        matched=cred.pid>0&&cred.pid as u32==self.pid&&cred.uid==uid();
                        bad|=!matched;
                    }else{
                        bad=true;
                        // The kernel installed any SCM_RIGHTS descriptors in
                        // our process. Close them even on a rejected frame.
                        if (*c).cmsg_level==libc::SOL_SOCKET&&(*c).cmsg_type==libc::SCM_RIGHTS{
                            for i in 0..len/size_of::<libc::c_int>(){
                                libc::close(libc::CMSG_DATA(c).cast::<libc::c_int>().add(i).read_unaligned());
                            }
                        }
                    }
                    c=libc::CMSG_NXTHDR(&msg,c);
                }
                if bad||!matched{return Err(io::ErrorKind::PermissionDenied.into())}
                Ok(n as usize)
            }
        }
    }

    fn verify_image(pid:u32,image:&File)->Result<(),Error>{
        let live=fs::metadata(format!("/proc/{pid}/exe")).map_err(|_|Error::Forbidden)?;
        let known=image.metadata().map_err(|_|Error::Forbidden)?;
        if (live.dev(),live.ino())!=(known.dev(),known.ino()){return Err(Error::Forbidden)}
        Ok(())
    }

    // Never retain a reusable PID after its management server disconnects.
    #[cfg(feature="repository-sync")]
    pub(crate) struct DesktopIdentity{
        pid:u32,image:std::sync::Weak<File>,
        reads:std::sync::Arc<std::sync::atomic::AtomicU8>,
    }
    #[cfg(feature="repository-sync")]
    const DIRECTORY_SENT:u8=1;
    #[cfg(feature="repository-sync")]
    const SOURCE_SENT:u8=2;
    #[cfg(feature="repository-sync")]
    impl DesktopIdentity{
        pub(crate) fn delivered(&self)->Result<(bool,bool),Error>{
            self.pid()?;
            let sent=self.reads.load(std::sync::atomic::Ordering::Acquire);
            Ok((sent&DIRECTORY_SENT!=0,sent&SOURCE_SENT!=0))
        }
        pub(crate) fn pid(&self)->Result<u32,Error>{
            let image=self.image.upgrade().ok_or(Error::Forbidden)?;
            verify_image(self.pid,&image)?;
            Ok(self.pid)
        }
    }

    fn desktop_environment(cmd:&mut Command,workspace:&str,fd:i32,store:Option<&Path>)->Result<(),Error>{
        cmd.env_clear().env(FD,fd.to_string()).env("TRIAI_WORKSPACE",workspace);
        if let Some(root)=store{
            if !root.is_absolute(){return Err(Error::Forbidden)}
            cmd.env("TRIAI_STORE",root);
        }
        for key in ["DISPLAY","WAYLAND_DISPLAY","XDG_RUNTIME_DIR","XAUTHORITY","DBUS_SESSION_BUS_ADDRESS",
            "HOME","LANG"]{
            if let Some(v)=env::var_os(key){cmd.env(key,v);}
        }
        Ok(())
    }

    pub struct Server<F>{
        #[cfg(feature="repository-sync")]
        reads:std::sync::Arc<std::sync::atomic::AtomicU8>,
        child:Child,
        image:std::sync::Arc<File>,
        socket:UnixStream,
        grant:DesktopGrant,
        authorize:F,
        source:Option<SourceReader>,
        directory:Option<DirectoryReader>,
        publications:Option<PublicationReader>,
        bindings:Option<SourceReader>,
    }
    impl<F:Fn()->Result<DesktopGrant,Error>> Server<F>{
        /// The callback must reload the active repository-specific grant or
        /// fail. Its input comes exclusively from the trusted local host.
        pub fn spawn(desktop:&Path,authorize:F)->Result<Self,Error>{
            Self::start(desktop,authorize,&[],None)
        }

        #[cfg(feature="repository-sync")]
        pub(crate) fn spawn_for_store(desktop:&Path,authorize:F,store:Option<&Path>,source:Option<SourceReader>,
            directory:Option<DirectoryReader>,publications:Option<PublicationReader>)->Result<Self,Error>{
            // Browsing several publications grants metadata only. Refuse a
            // mixed source binding before creating the desktop process.
            if directory.is_some() && publications.is_some() && (store.is_none() || source.is_some()){
                return Err(Error::Forbidden)
            }
            let mut server=Self::start(desktop,authorize,&[],store)?;
            server.source=source;
            server.directory=directory;
            server.publications=publications;
            Ok(server)
        }

        #[cfg(feature="repository-sync")]
        pub(crate) fn desktop_identity(&self)->DesktopIdentity{
            DesktopIdentity{pid:self.child.id(),image:std::sync::Arc::downgrade(&self.image),
                reads:self.reads.clone()}
        }

        fn start(desktop:&Path,authorize:F,args:&[&str],store:Option<&Path>)->Result<Self,Error>{
            let grant=authorize()?;
            let image=executable(desktop,&grant)?;
            let (socket,inherited)=UnixStream::pair().map_err(|_|Error::Internal)?;
            credentials(&socket)?;
            credentials(&inherited)?;
            let fd=inherited.as_raw_fd();
            if fd<3{return Err(Error::Forbidden)}
            // Execute the checked inode, not a second lookup of a mutable path.
            let mut cmd=Command::new(format!("/proc/self/fd/{}",image.as_raw_fd()));
            cmd.arg0(desktop).args(args).stdin(Stdio::null());
            desktop_environment(&mut cmd,&grant.workspace,fd,store)?;
            // SAFETY: only fcntl and errno access in the post-fork child.
            // All unrelated descriptors retain their original CLOEXEC flags.
            unsafe{
                cmd.pre_exec(move||{
                    if libc::fcntl(fd,libc::F_SETFD,0)<0{return Err(io::Error::last_os_error())}
                    Ok(())
                });
            }
            let child=cmd.spawn().map_err(|_|Error::Forbidden)?;
            Ok(Self{child,image:std::sync::Arc::new(image),socket,grant,authorize,
                #[cfg(feature="repository-sync")]
                reads:Default::default(),
                source:None,directory:None,publications:None,bindings:None})
        }

        #[cfg(feature="repository-sync")]
        pub(crate) fn attach_bindings(&mut self,handler:SourceReader){self.bindings=Some(handler);}

        fn check(&mut self)->Result<(),Error>{
            if (self.authorize)().as_ref()!=Ok(&self.grant)
                || self.child.try_wait().map_err(|_|Error::Forbidden)?.is_some(){
                return Err(Error::Forbidden)
            }
            verify_image(self.child.id(),&self.image)
        }

        pub fn shutdown_handle(&self)->Result<UnixStream,Error>{
            self.socket.try_clone().map_err(|_|Error::Internal)
        }

        /// Close the port and return the process to its supervisor for reaping.
        pub fn into_child(self)->Child{self.child}

        /// Serve once on a dedicated thread. A failed handshake, disconnected
        /// client or revoked grant permanently closes this management channel.
        pub fn serve(&mut self,backend:&mut impl Backend)->Result<(),Error>{
            let result=self.session(backend);
            let _=self.socket.shutdown(Shutdown::Both);
            result
        }

        fn session(&mut self,backend:&mut impl Backend)->Result<(),Error>{
            self.socket.set_read_timeout(Some(WAIT)).map_err(|_|Error::Internal)?;
            let pid=self.child.id();
            let hello=read_frame::<Hello>(&mut Sender{socket:&self.socket,pid},256)
                .map_err(|_|Error::Forbidden)?.negotiate(true)?;
            self.check()?;
            write_frame(&mut self.socket,&hello,hello.max_frame)?;
            write_frame(&mut self.socket,&Binding{workspace:self.grant.workspace.clone(),
                repository:self.grant.repository.clone(),source:self.source.is_some(),
                directory:self.directory.is_some(),publications:self.publications.is_some(),
                bindings:self.bindings.is_some()},hello.max_frame)?;
            self.socket.set_read_timeout(None).map_err(|_|Error::Internal)?;
            loop{
                let request=read_frame::<Request>(&mut Sender{socket:&self.socket,pid},hello.max_frame)?;
                self.check()?;
                if !request.valid_id(){return Err(Error::Forbidden)}
                let editing=matches!(request.op.as_str(),"binding_read"|"binding_save");
                if editing||matches!(request.op.as_str(),CALL_SOURCE|LIST_DIRECTORY)||publication_op(&request.op){
                    let response=if editing{
                        let handle=self.bindings.as_ref().ok_or(Error::Forbidden)?;
                        binding_request(&request,&self.grant.workspace,&self.grant.repository)?;
                        handle(&request).and_then(|v|binding_result(&request,v))
                    }else if publication_op(&request.op){
                        let read=self.publications.as_ref().ok_or(Error::Forbidden)?;
                        publication_request(&request,&self.grant.workspace)?;
                        read(&request).and_then(|v|if request.op==super::search::OP {
                            super::search::checked(&request,v,&self.grant.repository)
                        }else{publication_result(&request,v)})
                    }else if request.op==LIST_DIRECTORY{
                        let read=self.directory.as_ref().ok_or(Error::Forbidden)?;
                        directory_request(&request,&self.grant.workspace,&self.grant.repository)?;
                        read(&request).and_then(|v|directory_result(&request,v))
                    }else{
                        let read=self.source.as_ref().ok_or(Error::Forbidden)?;
                        source_request(&request,&self.grant.workspace,&self.grant.repository)?;
                        read(&request).and_then(|v|source_result(&request,v))
                    };
                    let reply=match response{
                        Ok(result)=>Response::Success{id:request.id,result},
                        Err(error)=>Response::Failure{id:request.id,error},
                    };
                    self.check()?;
                    write_frame(&mut self.socket,&reply,hello.max_frame)?;
                    // Bound to this window only. A grant, a failed reply, or
                    // an interrupted write never counts as an observation.
                    #[cfg(feature="repository-sync")]
                    if matches!(reply,Response::Success{..}) {
                        let bit=match request.op.as_str(){
                            LIST_DIRECTORY=>DIRECTORY_SENT,
                            CALL_SOURCE=>SOURCE_SENT,
                            _=>continue,
                        };
                        self.reads.fetch_or(bit,std::sync::atomic::Ordering::Release);
                    }
                    continue
                }
                let caller=match request.op.as_str(){
                    OP=>Caller::Desktop("repositories"),
                    name if task_op(name)=>Caller::Desktop("tasks"),
                    _=>return Err(Error::Forbidden),
                };
                let access=Access{repository:&self.grant.repository,profiles:&self.grant.profiles,
                    dependencies:&self.grant.dependencies};
                let scope=Scope{workspace:&self.grant.workspace,permissions:&BTreeSet::from([Permission::Read,Permission::Manage])};
                let reply=match access.dispatch(backend,caller,&scope,&request){
                    Ok(value)=>value,
                    Err(error)=>Response::Failure{id:request.id,error},
                };
                self.check()?;
                write_frame(&mut self.socket,&reply,hello.max_frame)?;
            }
        }
    }

    pub struct Client{
        socket:UnixStream,
        parent:u32,
        binding:Binding,
        next_task:u64,
    }

    impl Client{
        /// Only the original child can use this descriptor. The server also
        /// checks actual senders, including on a descriptor copied by fork.
        pub fn inherited(workspace:&str)->Result<Self,Error>{
            let fd=env::var(FD).ok().and_then(|s|s.parse::<i32>().ok()).filter(|i|*i>=3)
                .ok_or(Error::Forbidden)?;
            // SAFETY: duplicate, never take ownership of an fd named by the
            // environment. Only successful duplication creates a new owner.
            let socket=unsafe{
                let copy=libc::fcntl(fd,libc::F_DUPFD_CLOEXEC,3);
                if copy<0{return Err(Error::Forbidden)}
                UnixStream::from_raw_fd(copy)
            };
            let peer=rustix::net::sockopt::socket_peercred(&socket).map_err(|_|Error::Forbidden)?;
            // SAFETY: getppid takes no arguments. Only restore CLOEXEC after
            // validating the duplicated socket against its actual creator.
            let parent=unsafe{libc::getppid()};
            if parent<=1||peer.pid.as_raw_pid()!=parent||peer.uid.as_raw()!=uid()
                ||unsafe{libc::fcntl(fd,libc::F_SETFD,libc::FD_CLOEXEC)}<0{
                return Err(Error::Forbidden)
            }
            let parent=parent as u32;
            let binding=match Self::handshake(&socket,parent,workspace){
                Ok(value)=>value,
                Err(error)=>{
                    let _=socket.shutdown(Shutdown::Both);
                    return Err(error)
                }
            };
            Ok(Self{socket,parent,binding,next_task:0})
        }
        fn handshake(socket:&UnixStream,parent:u32,workspace:&str)->Result<Binding,Error>{
            socket.set_read_timeout(Some(WAIT)).map_err(|_|Error::Forbidden)?;
            socket.set_write_timeout(Some(WAIT)).map_err(|_|Error::Forbidden)?;
            let mut out=socket;
            write_frame(&mut out,&Hello{protocol:VERSION,max_frame:MAX_FRAME},256)?;
            let mut incoming=Sender{socket,pid:parent};
            let hello=read_frame::<Hello>(&mut incoming,256)?;
            if hello.protocol!=VERSION||hello.max_frame!=MAX_FRAME{return Err(Error::BadProtocol)}
            let binding=read_frame::<Binding>(&mut incoming,MAX_FRAME)?;
            if !identity(workspace)||binding.workspace!=workspace||!identity(&binding.repository)
                || (binding.directory && binding.publications && binding.source){
                return Err(Error::Forbidden)
            }
            Ok(binding)
        }
        pub fn repository(&self)->&str{&self.binding.repository}
        pub fn bindings_enabled(&self)->bool{self.binding.bindings}
        pub fn bindings(&mut self,request:&Request)->Result<Value,Error>{
            if !self.bindings_enabled(){return Err(Error::Forbidden)}
            binding_request(request,&self.binding.workspace,&self.binding.repository)?;
            self.read_reply(request,binding_result)
        }
        pub fn publications_enabled(&self)->bool{self.binding.publications}
        pub fn publication(&mut self,request:&Request)->Result<Value,Error>{
            if !self.publications_enabled(){return Err(Error::Forbidden)}
            publication_request(request,&self.binding.workspace)?;
            if request.op==super::search::OP{
                let repository=self.binding.repository.clone();
                return self.read_reply(request,|req,value|super::search::checked(req,value,&repository))
            }
            self.read_reply(request,publication_result)
        }
        pub fn source_enabled(&self)->bool{self.binding.source}
        pub fn source(&mut self,request:&Request)->Result<Value,Error>{
            if !self.source_enabled(){return Err(Error::Forbidden)}
            source_request(request,&self.binding.workspace,&self.binding.repository)?;
            self.read_reply(request,source_result)
        }
        pub fn directory_enabled(&self)->bool{self.binding.directory}
        pub fn directory(&mut self,request:&Request)->Result<Value,Error>{
            if !self.directory_enabled(){return Err(Error::Forbidden)}
            directory_request(request,&self.binding.workspace,&self.binding.repository)?;
            self.read_reply(request,directory_result)
        }
        fn read_reply(&mut self,request:&Request,check:impl FnOnce(&Request,Value)->Result<Value,Error>)->Result<Value,Error>{
            let result=match self.transfer(request){
                // NO_RELEASE is scoped to this selector. A correlated
                // business error leaves the next authorized version usable.
                Ok(Response::Failure{error,..})=>return Err(error),
                Ok(Response::Success{result,..})=>check(request,result),
                Err(error)=>Err(error),
            };
            if result.is_err(){let _=self.socket.shutdown(Shutdown::Both);}
            result
        }
        pub fn shutdown_handle(&self)->Result<UnixStream,Error>{
            self.socket.try_clone().map_err(|_|Error::Internal)
        }
        pub fn call(&mut self,req:Request)->Result<Response,Error>{
            let result=self.exchange(req);
            if result.is_err(){let _=self.socket.shutdown(Shutdown::Both);}
            result
        }
        /// Dedicated task API. No generic local-operation forwarding. The
        /// server derives the repository and caller rights from its live grant.
        pub fn jobs(&mut self,input:LocalInput)->Result<LocalOutput,Error>{
            let task=Task::check(&input,&self.binding.workspace)?;
            let mut wire=serde_json::to_value(input).map_err(|_|Error::BadQuery)?;
            let op=wire["op"].as_str().filter(|op|task_op(op)).ok_or(Error::Forbidden)?.to_owned();
            let mut args=wire["data"].take();
            args["repository"]=serde_json::Value::from(self.binding.repository.clone());
            self.next_task=self.next_task.checked_add(1).ok_or(Error::Internal)?;
            let req=Request{id:format!("task-{}",self.next_task),op,args};
            let result=self.transfer(&req).and_then(|reply|{
                match reply{
                    Response::Failure{error,..}=>Err(error),
                    Response::Success{result,..}=>{
                        let value=serde_json::json!({"op":req.op,"data":result});
                        let output=serde_json::from_value(value).map_err(|_|Error::BadFrame)?;
                        task.verify(&output)?;
                        if matches!(&output,LocalOutput::JobRetry{job_id} if req.args["job_id"]==*job_id){
                            return Err(Error::BadFrame)
                        }
                        Ok(output)
                    }
                }
            });
            if matches!(result,Err(Error::BadFrame|Error::BadProtocol)){
                let _=self.socket.shutdown(Shutdown::Both);
            }
            result
        }
        fn transfer(&mut self,req:&Request)->Result<Response,Error>{
            write_frame(&mut self.socket,req,MAX_FRAME)?;
            let reply=read_frame::<Response>(&mut Sender{socket:&self.socket,pid:self.parent},MAX_FRAME)?;
            if reply.id()!=req.id{return Err(Error::BadFrame)}
            Ok(reply)
        }
        fn exchange(&mut self,req:Request)->Result<Response,Error>{
            if req.op!=OP||!req.valid_id()||req.args["workspace"]!=self.binding.workspace
                ||req.args["repository"]!=self.binding.repository{return Err(Error::Forbidden)}
            let reply=self.transfer(&req)?;
            if let Response::Success{result,..}=&reply{
                let status:Status=serde_json::from_value(result.clone()).map_err(|_|Error::BadFrame)?;
                status.check(&self.binding.workspace,&self.binding.repository)?;
            }
            Ok(reply)
        }
    }
    impl Drop for Client{
        fn drop(&mut self){let _=self.socket.shutdown(Shutdown::Both);}
    }

    #[cfg(test)]
    mod tests{
        use super::*;
        use crate::repository_sync::Action;
        use serde_json::json;
        use std::{cell::Cell,io::Write};
        include!("../../tests/support/repository_client.rs");

        fn directory_root()->Request{
            Request{id:"directory-1".into(),op:LIST_DIRECTORY.into(),args:json!({
                "workspace":"w","repository":"r","release":"a","path":"","cursor":null
            })}
        }

        fn listing()->Value{
            json!({"workspace":"w","repository":"r","release":"a","path":"",
                "commit":"a".repeat(40),"next":null,"entries":[{"name":"库","directory":true}]})
        }

        #[test]
        fn directory_is_opt_in_and_independent_of_original_source(){
            let (socket,mut peer)=UnixStream::pair().unwrap();
            for stream in [&socket,&peer]{
                credentials(stream).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            }
            let legacy=json!({"workspace":"w","repository":"r","source":true});
            let binding:Binding=serde_json::from_value(legacy.clone()).unwrap();
            assert_eq!(serde_json::to_value(&binding).unwrap(),legacy);
            let pid=std::process::id();
            let mut client=Client{socket,parent:pid,binding,next_task:0};
            let request=directory_root();
            assert!(client.source_enabled());
            assert!(!client.directory_enabled());
            assert_eq!(client.directory(&request),Err(Error::Forbidden));
            client.binding=serde_json::from_value(json!({"workspace":"w","repository":"r","directory":true})).unwrap();
            assert!(client.directory_enabled());
            assert!(!client.source_enabled());
            assert_eq!(client.source(&request),Err(Error::Forbidden));
            let reply=Response::Success{id:request.id.clone(),result:listing()};
            write_frame(&mut peer,&reply,MAX_FRAME).unwrap();
            assert_eq!(client.directory(&request),Ok(listing()));
            let sent=read_frame::<Request>(&mut Sender{socket:&peer,pid},MAX_FRAME).unwrap();
            assert_eq!(sent.op,LIST_DIRECTORY);
            assert_eq!(sent.args,request.args);
        }

        #[test]
        fn directory_validates_identity_counter_path_and_cursor(){
            let check=|req:&Request|directory_request(req,"w","r");
            let mut req=directory_root();
            assert_eq!(check(&req),Ok(()));
            assert_eq!(directory_request(&req,"other","r"),Err(Error::Forbidden));
            assert_eq!(directory_request(&req,"w","other"),Err(Error::Forbidden));
            req.op=CALL_SOURCE.into();
            assert_eq!(check(&req),Err(Error::Forbidden));
            req.op=LIST_DIRECTORY.into();
            for id in ["directory-0","directory-01","directory-","source-1","directory-+1"]{
                req.id=id.into();
                assert_eq!(check(&req),Err(Error::BadQuery));
            }
            req.id=format!("directory-{}","9".repeat(118));
            assert_eq!(check(&req),Ok(()));
            req.id.push('0');
            assert_eq!(check(&req),Err(Error::BadQuery));
            let mut req=directory_root();
            for path in ["/","a/","/a","a//b","a/../b",".","a/.",r"a\b","c:dir","a\n"]{
                req.args["path"]=json!(path);
                assert_eq!(check(&req),Err(Error::BadQuery));
            }
            let prefix=format!("{}/","蜜".repeat(85)).repeat(15);
            let max=format!("{prefix}{}/y","x".repeat(254));
            assert_eq!(max.len(),4096);
            req.args["path"]=json!(max);
            assert_eq!(check(&req),Ok(()));
            for invalid in [format!("{max}z"),"蜜".repeat(86)]{
                req.args["path"]=json!(invalid);
                assert_eq!(check(&req),Err(Error::BadQuery));
            }
            req.args["path"]=json!("src/目录");
            req.args["cursor"]=json!("b".repeat(64));
            assert_eq!(check(&req),Ok(()));
            for bad in [json!("a".repeat(40)),json!("F".repeat(64)),json!(1)]{
                req.args["cursor"]=bad;
                assert_eq!(check(&req),Err(Error::BadCursor));
            }
            req.args.as_object_mut().unwrap().remove("cursor");
            req.args["source"]=json!(true);
            assert_eq!(check(&req),Err(Error::BadCursor));
        }

        #[test]
        fn directory_response_binds_selector_and_refuses_extra_content(){
            let mut req=directory_root();
            let mut page=listing();
            page["commit"]=json!("f".repeat(64));
            page["next"]=json!("e".repeat(64));
            let entries:Vec<_>=(0..65).map(|i|json!({"name":format!("file-{i}"),"directory":false})).collect();
            page["entries"]=json!(entries[..64]);
            assert!(directory_result(&req,page.clone()).is_ok());
            req.args["cursor"]=page["next"].clone();
            assert_eq!(directory_result(&req,page),Err(Error::BadFrame));
            for (field,bad) in [
                ("workspace",json!("other")),("repository",json!("other")),("release",json!("b")),
                ("path",json!("private")),("commit",json!("A".repeat(40))),("next",json!("a".repeat(40))),
                ("entries",json!(entries)),("entries",json!([{"name":"../a","directory":false}])),
                ("entries",json!([{"name":"a","directory":false,"bytes":"secret"}])),
                ("entries",json!([{"name":"a","directory":true},{"name":"a","directory":false}])),
                ("entries",json!([{"name":"a","directory":0}])),("bytes",json!("secret")),
            ]{
                let mut bad_page=listing();
                bad_page[field]=bad;
                assert_eq!(directory_result(&req,bad_page),Err(Error::BadFrame));
            }
        }

        #[test]
        fn source_requires_an_explicit_capability_and_a_bound_call(){
            let binding:Binding=serde_json::from_value(json!({"workspace":"w","repository":"r"})).unwrap();
            assert!(!binding.source);
            assert!(serde_json::to_value(&binding).unwrap().get("source").is_none());
            let (socket,_other)=UnixStream::pair().unwrap();
            let mut client=Client{socket,parent:std::process::id(),binding,next_task:0};
            let mut request=Request{id:"q".into(),op:CALL_SOURCE.into(),args:json!({
                "workspace":"w","repository":"r","release":"published","honey_id":"h",
                "args":["18446744073709551616","0","23"]
            })};
            assert_eq!(source_request(&request,"w","r"),Ok(()));
            assert_eq!(client.source(&request),Err(Error::Forbidden));
            assert_eq!(source_request(&request,"other","r"),Err(Error::Forbidden));
            assert_eq!(source_request(&request,"w","other"),Err(Error::Forbidden));
            for bad in [json!(["1","2"]),json!(["1","01","3"]),json!(["1",2,"3"]),json!(["1","-1","3"])]{
                request.args["args"]=bad;
                assert_eq!(source_request(&request,"w","r"),Err(Error::BadQuery));
            }
            request.args["args"]=json!(["1","2","3"]);
            request.args["path"]=json!("user-selected");
            assert_eq!(source_request(&request,"w","r"),Err(Error::BadQuery));
            request.op="source".into();
            assert_eq!(source_request(&request,"w","r"),Err(Error::Forbidden));
        }

        #[test]
        fn missing_archive_can_be_retried_on_the_same_private_connection(){
            let (socket,mut peer)=UnixStream::pair().unwrap();
            for stream in [&socket,&peer]{
                credentials(stream).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            }
            let pid=std::process::id();
            let binding=Binding{workspace:"w".into(),repository:"r".into(),source:true,directory:false,publications:false,bindings:false};
            let mut client=Client{socket,parent:pid,binding,next_task:0};
            let mut request=Request{id:"source-1".into(),op:CALL_SOURCE.into(),args:json!({
                "workspace":"w","repository":"r","release":"a","honey_id":"a".repeat(64),"args":["1","2","3"]
            })};
            let missing=Response::Failure{id:request.id.clone(),error:Error::BadSource};
            write_frame(&mut peer,&missing,MAX_FRAME).unwrap();
            assert_eq!(client.source(&request),Err(Error::BadSource));
            let first=read_frame::<Request>(&mut Sender{socket:&peer,pid},MAX_FRAME).unwrap();
            assert_eq!(first.id,request.id);
            request.id="source-2".into();
            let mut restored=request.args.clone();
            restored["offset"]=json!("3");
            restored["chunk"]=json!(STANDARD.encode("调用"));
            let reply=Response::Success{id:request.id.clone(),result:restored.clone()};
            write_frame(&mut peer,&reply,MAX_FRAME).unwrap();
            assert_eq!(client.source(&request),Ok(restored));
            let retry=read_frame::<Request>(&mut Sender{socket:&peer,pid},MAX_FRAME).unwrap();
            assert_eq!(retry.id,request.id);
            assert_eq!(retry.args,first.args);
        }

        #[test]
        fn source_reply_is_bounded_and_cannot_change_the_requested_call(){
            let request=Request{id:"q".into(),op:CALL_SOURCE.into(),args:json!({
                "workspace":"w","repository":"r","release":"a","honey_id":"h","args":["1","2","3"]
            })};
            let mut reply=request.args.clone();
            reply["offset"]=json!("17");
            reply["chunk"]=json!(STANDARD.encode(vec![0;MAX_SOURCE]));
            assert_eq!(source_result(&request,reply.clone()),Ok(reply.clone()));
            for (key,v) in [
                ("workspace",json!("x")),("repository",json!("x")),("release",json!("x")),
                ("honey_id",json!("x")),("args",json!(["1","3","2"])),("extra",json!("x")),
                ("offset",json!("01")),("offset",json!(u64::MAX.to_string())),
                ("chunk",json!("!")),("chunk",json!("")),("chunk",json!(STANDARD.encode(vec![0;MAX_SOURCE+1]))),
            ]{
                let mut bad=reply.clone();
                bad[key]=v;
                assert_eq!(source_result(&request,bad),Err(Error::BadFrame));
            }
        }

        #[test]
        fn task_channel_refuses_other_operations_and_workspace(){
            for input in [
                LocalInput::Cancel{request_id:"1".into()},
                LocalInput::Build{workspace:"w".into(),revision:"1".into()},
                LocalInput::JobCancel{workspace:"other".into(),job_id:"j1".into()},
                LocalInput::JobRetry{workspace:"other".into(),job_id:"j1".into()},
            ]{
                assert!(matches!(Task::check(&input,"w"),Err(Error::Forbidden)));
            }
            let bad=LocalInput::JobEvents{workspace:"w".into(),job_id:"j1".into(),after:"01".into()};
            assert!(matches!(Task::check(&bad,"w"),Err(Error::BadCursor)));
            assert_eq!(Task::List.verify(&LocalOutput::Jobs{job_ids:vec!["j1".into(),"j1".into()]}),Err(Error::BadFrame));
        }

        #[test]
        fn task_resumption_requires_contiguous_events_or_one_reset(){
            let item=|n:&str,phase:&str,revision:&str,reset:bool|
                json!({"sequence":n,"phase":phase,"revision":revision,"reset":reset}).to_string();
            let check=|events,gap|Task::Events(2).verify(&LocalOutput::JobEvents{
                sequence:"4".into(),events,gap,
            });
            let first=item("3","analyzing","1",false);
            let last=item("4","cancelled","1",false);
            assert_eq!(check(vec![first.clone(),last.clone()],false),Ok(()));
            assert_eq!(check(vec![item("4","cancelled","1",true)],true),Ok(()));
            assert_eq!(check(vec![last.clone()],false),Err(Error::BadFrame));
            assert_eq!(check(vec![last.clone()],true),Err(Error::BadFrame));
            assert_eq!(check(vec![first.clone(),first.clone()],false),Err(Error::BadFrame));
            assert_eq!(check(vec![first,item("4","cancelled","2",false)],false),Err(Error::BadFrame));
            assert_eq!(check(vec![item("3","cancelled","1",false),item("4","indexing","1",false)],false),Err(Error::BadFrame));
        }

        #[test]
        fn store_is_explicit_and_the_private_channel_survives_environment_reset(){
            use std::ffi::OsStr;
            let mut command=Command::new("desktop");
            for store in [Some(Path::new("/approved/instance")),None]{
                command.env("TRIAI_STORE","/other").env("LD_PRELOAD","untrusted")
                    .env("TRIAI_WORKSPACE","foreign").env(FD,"50");
                desktop_environment(&mut command,"ws",7,store).unwrap();
                let value=|key:&str|command.get_envs().find(|(name,_)|*name==OsStr::new(key)).and_then(|(_,v)|v);
                assert_eq!(value("TRIAI_STORE"),store.map(Path::as_os_str));
                assert_eq!(value("TRIAI_WORKSPACE"),Some(OsStr::new("ws")));
                assert_eq!(value(FD),Some(OsStr::new("7")));
                assert_eq!(value("LD_PRELOAD"),None);
            }
            assert_eq!(desktop_environment(&mut command,"ws",7,Some(Path::new("relative"))),Err(Error::Forbidden));
        }

        fn grant(path:&Path)->DesktopGrant{
            let mut hash=Sha256::new();
            io::copy(&mut File::open(path).unwrap(),&mut hash).unwrap();
            DesktopGrant{workspace:"w".into(),repository:"r".into(),
                profiles:BTreeSet::from(["local".into()]),dependencies:BTreeSet::from(["lock".into()]),
                desktop_sha256:format!("{:x}",hash.finalize())}
        }

        #[test]
        fn unknown_image_and_same_uid_wrong_process_are_rejected(){
            let path=env::current_exe().unwrap();
            let mut policy=grant(&path);
            policy.desktop_sha256="0".repeat(64);
            assert!(matches!(Server::spawn(&path,||Ok(policy.clone())),Err(Error::Forbidden)));
            assert!(matches!(Server::spawn(&path,||Err(Error::Forbidden)),Err(Error::Forbidden)));
            let (mut send,recv)=UnixStream::pair().unwrap();
            credentials(&recv).unwrap();
            send.write_all(b"ab").unwrap();
            let mut data=[0u8;1];
            let mut sender=Sender{socket:&recv,pid:std::process::id()};
            sender.read_exact(&mut data).unwrap();
            assert_eq!(data,*b"a");
            sender.pid+=1;
            assert_eq!(sender.read_exact(&mut data).unwrap_err().kind(),io::ErrorKind::PermissionDenied);
        }

        struct Host<'a>(&'a Cell<bool>);
        impl Backend for Host<'_>{
            fn status(&self)->Result<Status,Error>{
                Ok(Status{
                    workspace:"w".into(),repository:"r".into(),revision:"1".into(),
                    enabled:true,paused:false,interval_seconds:300,running:false,manual_pending:false,
                    default_tracking:None,last_success:None,next_sync:None,failure:None,branches:vec![],
                })
            }
            fn change(&mut self,expected:u64,action:Action)->Result<Status,Error>{
                assert_eq!(expected,1);
                assert!(matches!(action,Action::Sync));
                self.0.set(false);
                self.status()
            }
        }

        #[test]
        fn child_only_channel_rechecks_grant_before_reply(){
            if env::var_os(FD).is_some(){
                exercise();
                return
            }
            let (path,standalone)=match (env::var_os("TRIAI_TEST_DESKTOP"),env::var_os("TRIAI_TEST_DESKTOP_SHA256")){
                (None,None)=>(env::current_exe().unwrap(),None),
                (Some(path),Some(digest))=>(std::path::PathBuf::from(path),Some(digest.into_string().expect("desktop digest"))),
                _=>panic!("standalone test requires both desktop path and approved SHA-256"),
            };
            assert!(path.is_absolute());
            let policy=grant(&path);
            let active=Cell::new(true);
            let reload=||active.get().then(||policy.clone()).ok_or(Error::Forbidden);
            let mut server=if let Some(expected)=standalone{
                assert_eq!(policy.desktop_sha256,expected,"unapproved test desktop");
                Server::spawn(&path,reload)
            }else{
                Server::start(&path,reload,&[
                    "--exact","repository_sync::port::linux::tests::child_only_channel_rechecks_grant_before_reply",
                    "--test-threads=1","--nocapture",
                ],None)
            }.expect("launch verified repository client");
            #[cfg(feature="repository-sync")]
            let desktop=server.desktop_identity();
            #[cfg(feature="repository-sync")]
            assert_eq!(desktop.pid(),Ok(server.child.id()));
            let outcome=server.serve(&mut Host(&active));
            let status=server.into_child().wait().expect("reap repository client");
            #[cfg(feature="repository-sync")]
            assert_eq!(desktop.pid(),Err(Error::Forbidden));
            assert!(status.success(),
                "desktop exited with {status}; server={outcome:?}; sync dispatched={}; native={}; see child stderr for loader or protocol diagnostics",
                !active.get(),cfg!(feature="native"));
            assert_eq!(outcome,Err(Error::Forbidden));
            assert!(!active.get());
        }
    }
}

#[cfg(target_os="macos")]
pub struct Client{repository:String}
#[cfg(target_os="macos")]
impl Client{
    pub fn inherited(_: &str)->Result<Self,super::Error>{Err(super::Error::Forbidden)}
    pub fn source_enabled(&self)->bool{false}
    pub fn directory_enabled(&self)->bool{false}
    pub fn publications_enabled(&self)->bool{false}
    pub fn bindings_enabled(&self)->bool{false}
    pub fn bindings(&mut self,_:&super::Request)->Result<serde_json::Value,super::Error>{Err(super::Error::Forbidden)}
    pub fn publication(&mut self,_:&super::Request)->Result<serde_json::Value,super::Error>{Err(super::Error::Forbidden)}
    pub fn directory(&mut self,_:&super::Request)->Result<serde_json::Value,super::Error>{Err(super::Error::Forbidden)}
    pub fn source(&mut self,_:&super::Request)->Result<serde_json::Value,super::Error>{Err(super::Error::Forbidden)}
    pub fn repository(&self)->&str{&self.repository}
    pub fn shutdown_handle(&self)->Result<std::os::unix::net::UnixStream,super::Error>{Err(super::Error::Forbidden)}
    pub fn call(&mut self,_:super::Request)->Result<super::Response,super::Error>{Err(super::Error::Forbidden)}
    pub fn jobs(&mut self,_:crate::protocol::local::LocalInput)
        ->Result<crate::protocol::local::LocalOutput,super::Error>{Err(super::Error::Forbidden)}
}
