//! One instance per SDK peer. Every active request exclusively owns a
//! transport. A parked cursor is exclusive to its exact continuation.
use rmcp::{RoleServer,service::RequestContext};
use serde_json::Value;
use std::{collections::BTreeSet,sync::{Arc,Mutex},time::{Duration,Instant}};
use triai_cli::{client::ClientError,local::{self,Local},tools::Exchange};
use triai_cli::tools::evidence::Boundary;
use triai_daemon::protocol::Error;

const BAD_CURSOR:ClientError=ClientError::Tool(Error::BadCursor);
const BUSY:ClientError=ClientError::Tool(Error::Busy);
const CANCELLED:ClientError=ClientError::Tool(Error::Cancelled);
// Expire parked sockets before the native server's idle timeout.
const LIFETIME:Duration=Duration::from_secs(25);
const MAX_PARKED:usize=4;
const MAX_SUBJECTS:usize=1024;

#[derive(Default)]
struct Control {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    running: Option<super::activity::Running>,
    stopped:bool,
    interrupt:Option<Box<dyn FnOnce()+Send>>,
}
type Shared=Arc<Mutex<Control>>;

// Even when the SDK drops the request future, release this waiter by
// closing only its dedicated socket. No other request can receive a late reply.
#[derive(Default)]
struct Guard(Shared);
impl Drop for Guard{
    fn drop(&mut self){
        let mut c=self.0.lock().unwrap_or_else(|e|e.into_inner());
        c.stopped=true;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if let Some(activity) = c.running.take() { activity.finish(Err(CANCELLED)); }
        if let Some(shutdown)=c.interrupt.take(){shutdown()}
    }
}

struct Worker {
    io:Local,
    control:Shared,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    workspace: Option<Arc<str>>,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    activity: Option<(super::activity::Sender, &'static str)>,
}
impl Exchange for Worker {
    fn send(&mut self,op:&str,args:Value)->Result<Value,ClientError>{
        // A reused peer has already validated this exact continuation or
        // honey subject. A fresh peer supplies the authenticated Head itself.
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let mut authorized = self.io.0.is_some();
        if self.io.0.is_none() {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            let connection = match self.workspace.as_deref() {
                Some(id) if op == "context" && args.get("release").is_none() => {
                    let (connection, context) = local::connect_desktop_context(id)?;
                    self.io.0 = Some(connection);
                    return Ok(context);
                }
                Some(id) => {
                    let (connection, context) = local::connect_desktop_context(id)?;
                    authorized = context["release"] == args["release"];
                    connection
                }
                None => local::connect()?,
            };
            #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
            let connection = local::connect()?;
            self.io.0 = Some(connection);
        }
        {
            let mut c=self.control.lock().map_err(|_|ClientError::Disconnected)?;
            if c.stopped{return Err(CANCELLED)}
            #[cfg(any(target_os="linux",target_os="macos",windows))]
            {
                c.interrupt=Some(Box::new(self.io.0.as_ref().ok_or(ClientError::Disconnected)?.interrupt_handle()?));
                if c.running.is_none() {
                    if let (Some((tx, client)), Some(workspace), Some(release)) =
                        (&self.activity, &self.workspace, args["release"].as_str())
                    {
                        if authorized || tx.known(release) {
                            c.running = tx.start(workspace, release, op, client, None);
                        }
                    }
                }
            }
        }
        self.io.send(op,args)
    }
}

struct Parked {
    io:Local,
    expiry:Instant,
    cursor:Option<String>,
    boundary:Option<Boundary>,
    subjects:BTreeSet<Subject>,
    // Some marks a one-time loan. Earlier handles continue to occupy server
    // capacity but are accessible through their independent original peer.
    prior:Option<usize>,
}
type Subject = [String;3];
fn subject(args:&Value,id:&str)->Subject {
    [args["workspace"].as_str().unwrap_or_default().to_owned(),
     args["release"].as_str().unwrap_or_default().to_owned(),id.to_owned()]
}
fn remember(ids:&mut BTreeSet<Subject>,value:&Value){
    for item in value["items"].as_array().into_iter().flatten().chain([&value["result"]]) {
        if let Some(id)=item["honey_id"].as_str(){
            ids.insert(subject(value,id));
        }
    }
}
// Cache only identities, never a context response or an authorization decision.
// Each lookup still goes to the daemon, including when a pin is already known.
#[derive(Default)]
struct ContextPins {
    implicit: Option<String>,
    releases: std::collections::BTreeMap<String, String>,
}
impl ContextPins {
    fn prepare(&self, args: &mut Value) -> Result<Option<String>, ClientError> {
        let workspace = match args.get("workspace") {
            Some(id) => Some(id.as_str().ok_or(ClientError::Tool(Error::BadQuery))?),
            None => match self.implicit.as_deref() {
                Some(id) => Some(id),
                None if self.releases.is_empty() => None,
                None if self.releases.len() == 1 => self.releases.keys().next().map(String::as_str),
                None => return Err(ClientError::Tool(Error::BadQuery)),
            },
        }.map(str::to_owned);
        // Leave omitted workspace omitted. Only the daemon can decide whether
        // implicit discovery is unambiguous and still permitted.
        if args.get("release").is_none() {
            if let Some(pin) = workspace.as_ref().and_then(|w| self.releases.get(w)) {
                args["release"] = Value::String(pin.clone());
            }
        }
        Ok(workspace)
    }

    fn record(&mut self, out: &Value, implicit: bool) -> Result<(), ClientError> {
        let bad = ClientError::Protocol(Error::BadFrame);
        let workspace = out["workspace"].as_str().ok_or(bad)?;
        let release = out["release"].as_str().ok_or(bad)?;
        self.releases.entry(workspace.to_owned()).or_insert_with(|| release.to_owned());
        if implicit {
            self.implicit = Some(workspace.to_owned());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Session {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    workspace: Option<Arc<str>>,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    activity: Option<super::activity::Sender>,
    pins: tokio::sync::Mutex<ContextPins>,
    parked:Arc<Mutex<Vec<Parked>>>,
    active:Mutex<std::collections::HashSet<rmcp::model::RequestId>>,
}

struct Live<'a>(&'a Session,rmcp::model::RequestId);
impl Drop for Live<'_>{
    fn drop(&mut self){if let Ok(mut ids)=self.0.active.lock(){ids.remove(&self.1);}}
}

// Bind the entire validated request including the cursor. Never log these keys.
fn key(op:&str,args:&Value)->String {format!("{op}:{args}")}
fn resume(op:&str,args:&Value)->Option<String>{
    let container=if op=="query"{&args["request"]}else{args};
    container.get("cursor").map(|_|key(op,args))
}
fn continuation(op:&str,mut args:Value,out:&Value)->Option<String>{
    let page=if op=="query" || op=="explain"{&out["result"]}else{out};
    let cursor=page.get("next_cursor")?.as_str()?;
    let dst=if op=="query"{&mut args["request"]}else{&mut args};
    dst["cursor"]=Value::String(cursor.into());
    Some(key(op,&args))
}
impl Session{
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(super) fn desktop(workspace: String) -> Self {
        Self {
            workspace: Some(workspace.into()),
            activity: super::activity::Sender::spawn(),
            ..Self::default()
        }
    }

    // Check scope before consuming a parked cursor or a honey-bound peer.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn bind(&self, op: &str, mut args: Value) -> Result<Value, ClientError> {
        if let Some(id) = self.workspace.as_deref() {
            if op == "context" && args.is_object() && args.get("workspace").is_none() {
                args["workspace"] = Value::String(id.to_owned());
            } else if args["workspace"].as_str().is_none() {
                return Err(ClientError::Tool(Error::BadQuery));
            } else if args["workspace"].as_str() != Some(id) {
                return Err(ClientError::Tool(Error::Forbidden));
            }
        }
        Ok(args)
    }

    fn start(&self,id:rmcp::model::RequestId)->Result<Live<'_>,ClientError>{
        let mut ids=self.active.lock().map_err(|_|BUSY)?;
        if ids.len()>=16{return Err(BUSY)}
        if !ids.insert(id.clone()){return Err(ClientError::Tool(Error::DuplicateRequest))}
        Ok(Live(self,id))
    }
    fn checkout(&self,token:Option<String>,honey:Option<Subject>,now:Instant)->Result<Parked,ClientError>{
        self.checkout_page(token,honey,now,0)
    }
    fn checkout_page(&self,token:Option<String>,honey:Option<Subject>,now:Instant,reserve:usize)->Result<Parked,ClientError>{
        let mut parked=self.parked.lock().map_err(|_|BUSY)?;
        parked.retain(|v|v.expiry>now);
        if token.is_some(){
            let i=parked.iter().position(|p|p.cursor==token).ok_or(BAD_CURSOR)?;
            let p=&parked[i];
            // Never move a continuation to a new connection or consume its
            // cursor when the next page could exhaust this peer.
            if reserve>MAX_SUBJECTS.saturating_sub(p.prior.unwrap_or(0)+p.subjects.len()){return Err(BUSY)}
            return Ok(parked.remove(i))
        }
        if let Some(honey)=honey {
            if let Some(i)=parked.iter().position(|p|p.subjects.contains(&honey)){
                if parked[i].cursor.is_some(){return Err(BUSY)}
                return Ok(parked.remove(i))
            }
        }
        Ok(Parked{io:Local::default(),expiry:now,cursor:None,boundary:None,subjects:BTreeSet::new(),prior:None})
    }
    fn ordinary(&self,args:&Value,now:Instant)->Result<Parked,ClientError>{
        let fresh=Parked{io:Local::default(),expiry:now,cursor:None,boundary:None,subjects:BTreeSet::new(),prior:None};
        let (Some(workspace),Some(release))=(args["workspace"].as_str(),args["release"].as_str())
            else{return Ok(fresh)};
        if workspace.trim().is_empty() || release.trim().is_empty(){return Ok(fresh)}
        let limit=args.get("limit").map_or(100,|v|v.as_u64().unwrap_or(0));
        if !(1..=100).contains(&limit){return Ok(fresh)}
        let mut peers=self.parked.lock().map_err(|_|BUSY)?;
        peers.retain(|p|p.expiry>now);
        // Cancellation shuts down the entire socket. Borrow only a redundant
        // peer whose complete set of handles survives independently, for at
        // least as long, on another idle socket in this same MCP session.
        let spare=peers.iter().enumerate().position(|(i,p)|{
            p.prior.is_none() && p.cursor.is_none() && !p.subjects.is_empty()
                && p.subjects.len()<=MAX_SUBJECTS-limit as usize
                && p.subjects.iter().all(|[w,r,_]|w==workspace && r==release)
                && peers[i+1..].iter().any(|other|other.cursor.is_none()
                    && other.expiry>=p.expiry && p.subjects.is_subset(&other.subjects))
        });
        // Only newly returned handles may acquire a fresh lifetime or become
        // coupled to a new cursor. The older handles stay on their own peer.
        Ok(match spare{
            Some(i)=>{
                let peer=peers.remove(i);
                Parked{io:peer.io,prior:Some(peer.subjects.len()),..fresh}
            }
            None=>fresh,
        })
    }
    #[cfg(test)]
    fn park(&self,cursor:Option<String>,io:Local,subjects:BTreeSet<Subject>)->Result<(),ClientError> {
        self.park_with_prior(cursor,io,subjects,None,None)
    }
    fn park_with_prior(&self,cursor:Option<String>,io:Local,subjects:BTreeSet<Subject>,prior:Option<usize>,boundary:Option<Boundary>)->Result<(),ClientError> {
        let expiry=Instant::now()+LIFETIME;
        let mut map=self.parked.lock().map_err(|_|BUSY)?;
        if cursor.is_some() && map.iter().any(|entry|entry.cursor==cursor){return Err(BUSY)}
        if map.len()>=MAX_PARKED {
            let i=map.iter().position(|p|p.cursor.is_none()).ok_or(BUSY)?;
            map.remove(i);
        }
        map.push(Parked{io,expiry,cursor,subjects,prior,boundary});
        // A cursor may never be presented. Reclaim without another request.
        let weak=Arc::downgrade(&self.parked);
        tokio::spawn(async move{
            tokio::time::sleep_until(expiry.into()).await;
            if let Some(map)=weak.upgrade(){
                if let Ok(mut entries)=map.lock(){entries.retain(|v|v.expiry>Instant::now())}
            }
        });
        Ok(())
    }
    pub(super) async fn call(&self,op:&'static str,args:Value,context:RequestContext<RoleServer>)->Result<Value,ClientError>{
        let guard = Guard::default();
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let started = Instant::now();
        let result = self.perform(op, args, &context, &guard).await;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if let (Some(tx), Some(workspace)) = (&self.activity, &self.workspace) {
            let running = guard.0.lock().unwrap_or_else(|e|e.into_inner()).running.take();
            let observed = running.is_some();
            if let Some(activity) = running {
                activity.finish(result.as_ref().map(|_| ()).map_err(|e| *e));
            }
            if let Ok(value) = &result {
                if let Some(release) = value["release"].as_str() {
                    tx.remember(release);
                    // An unseen historical release cannot be emitted from
                    // request input. Report only a validated terminal event.
                    if !observed && op != "context" {
                        let name = context.peer.peer_info().map(|peer| peer.client_info.name.as_str());
                        let client = super::activity::label(name.unwrap_or_default());
                        if let Some(call) = tx.start(workspace, release, op, client, Some(started)) {
                            call.finish(Ok(()));
                        }
                    }
                }
            }
        }
        result
    }

    async fn perform(&self, op: &'static str, args: Value, context: &RequestContext<RoleServer>,
                     guard: &Guard) -> Result<Value, ClientError> {
        let _live=self.start(context.id.clone())?;
        if context.ct.is_cancelled(){return Err(CANCELLED)}
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let args = self.bind(op, args)?;
        let mut args = args;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let implicit = args.get("workspace").is_none();
        let mut expected = None;
        // Serialize first resolution only. A failed or cancelled lookup drops
        // its guard without committing a pin. Waiting consumes the same deadline.
        let mut initializing = None;
        if op == "context" {
            let pins = tokio::select! {
                biased;
                _ = context.ct.cancelled() => return Err(CANCELLED),
                _ = tokio::time::sleep_until(deadline) => return Err(ClientError::Timeout),
                guard = self.pins.lock() => guard,
            };
            expected = pins.prepare(&mut args)?;
            if (implicit && pins.implicit.is_none())
                || !expected.as_ref().is_some_and(|w| pins.releases.contains_key(w))
            {
                initializing = Some(pins);
            }
        }
        let honey=args["subject"]["honey_id"].as_str().map(|id|subject(&args,id));
        let token=resume(op,&args);
        let Parked{io,mut subjects,prior,boundary,..}=if token.is_none() && honey.is_none()
            && matches!(op,"calls"|"search"|"references"|"trace"|"impact"){
            self.ordinary(&args,Instant::now())?
        }else if token.is_some() && matches!(op,"calls"|"references"|"trace"|"impact"){
            self.checkout_page(token,honey,Instant::now(),args["limit"].as_u64().unwrap_or(100) as usize)?
        }else{
            self.checkout(token,honey,Instant::now())?
        };
        let mut worker = Worker {
            io,
            control: guard.0.clone(),
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            workspace: self.workspace.clone(),
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            activity: self.activity.as_ref().filter(|_| op != "context").map(|tx| {
                let name = context.peer.peer_info().map(|peer| peer.client_info.name.as_str());
                (tx.clone(), super::activity::label(name.unwrap_or_default()))
            }),
        };
        let task=tokio::task::spawn_blocking(move||{
            let value=local::dispatch(&mut worker,op,args.clone())?;
            Ok::<_,ClientError>((worker.io,continuation(op,args,&value),value))
        });
        let (io,token,value)=tokio::select!{
            biased;
            _=context.ct.cancelled()=>return Err(CANCELLED),
            _=tokio::time::sleep_until(deadline)=>return Err(ClientError::Timeout),
            result=task=>result.map_err(|_|ClientError::Disconnected)??,
        };
        if context.ct.is_cancelled(){return Err(CANCELLED)}
        guard.0.lock().map_err(|_|BUSY)?.interrupt=None;
        let boundary = if matches!(op,"references"|"calls") {
            Boundary::advance_symbols(boundary, &value)?
        } else if matches!(op,"trace"|"impact") {
            Boundary::advance_changes(boundary, &value)?
        } else {
            Boundary::advance(boundary, &value)?
        };
        if expected.as_deref().is_some_and(|id| value["workspace"].as_str() != Some(id)) {
            return Err(ClientError::Tool(Error::Forbidden));
        }
        if let Some(ref mut pins) = initializing {
            pins.record(&value, implicit)?;
        }
        remember(&mut subjects,&value);
        if token.is_some() || !subjects.is_empty(){self.park_with_prior(token,io,subjects,prior,boundary)?}
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn honey_requires_original_peer_and_release(){
        let session=Session::default();
        let packet=json!({"workspace":"w","release":"r","result":{"honey_id":"h"}});
        let mut ids=BTreeSet::new();
        remember(&mut ids,&packet);
        let handle=Some(subject(&packet,"h"));
        session.park(None,Local::default(),ids.clone()).unwrap();
        let wrong=Some(subject(&json!({"workspace":"w","release":"r2"}),"h"));
        assert!(session.checkout(None,wrong,Instant::now()).unwrap().subjects.is_empty());
        assert!(Session::default().checkout(None,handle.clone(),Instant::now()).unwrap().subjects.is_empty());
        assert_eq!(session.checkout(None,handle,Instant::now()).unwrap().subjects,ids);
    }

    #[tokio::test]
    async fn cursor_requires_exact_context_and_expires() {
        let session=Session::default();
        let foreign=Session::default();
        let mut q=json!({"workspace":"w","release":"old","request":{"op":"select","args":[null],"limit":1}});
        let key=continuation("query",q.clone(),&json!({"result":{"next_cursor":"page"}})).unwrap();
        session.park(Some(key),Local::default(),BTreeSet::new()).unwrap();
        q["request"]["cursor"]=json!("page");
        let mut wrong=q.clone();
        wrong["release"]=json!("new");
        assert!(matches!(session.checkout(resume("query",&wrong),None,Instant::now()),Err(BAD_CURSOR)));
        assert!(matches!(foreign.checkout(resume("query",&q),None,Instant::now()),Err(BAD_CURSOR)));
        assert!(matches!(session.checkout(resume("query",&q),None,Instant::now()+LIFETIME),Err(BAD_CURSOR)));
        assert!(matches!(session.checkout(resume("query",&q),None,Instant::now()),Err(BAD_CURSOR)));
    }

    #[test]
    fn request_ids_reused_by_another_proxy_are_independent(){
        let a=Session::default();
        let b=Session::default();
        let id=rmcp::model::RequestId::Number(4);
        let first=a.start(id.clone()).unwrap();
        let _other=b.start(id.clone()).unwrap();
        assert!(a.start(id.clone()).is_err());
        drop(first);
        assert!(a.start(id.clone()).is_ok());
        assert!(b.start(id).is_err());
    }
}
