//! One local, single-flight session per window. The process selects a route.
//! Only the authenticated daemon can grant access to a release.
use serde_json::Value;
type Reply<T> = Result<T, &'static str>;
use serde_json::json;
#[cfg(unix)]
use std::{net::Shutdown, os::unix::net::UnixStream};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicU64, Ordering}},
    time::Duration,
};
use triai_core::plan::Plan;
use triai_daemon::{
    instance::Instance,
    protocol::{CATALOG, Error, Hello, MAX_FRAME, Permission, Request, Response, Scope, VERSION},
    transport::{read_frame, write_frame},
};

const OFFLINE: &str = "UNAVAILABLE";
const DENIED: &str = "FORBIDDEN";
static NEXT: AtomicU64 = AtomicU64::new(1);
static PLAN: OnceLock<Option<Plan>> = OnceLock::new();

#[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
#[path = "local/activation.rs"]
mod activation;
#[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
#[path = "local/position_pipe.rs"]
mod position_pipe;
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
#[path = "local/activation_tests.rs"]
mod activation_tests;
#[cfg(all(test,unix))]
#[path = "local/position_tests.rs"]
mod position_tests;
#[cfg(windows)]
#[path = "local/windows.rs"]
mod windows;

pub struct Bridge {
    // Once published, workspace and generation can be borrowed for the
    // lifetime of the bridge. Disconnect revokes access, never replaces them.
    session: OnceLock<Arc<Session>>,
    route: Mutex<Route>,
}
#[derive(PartialEq, Eq)]
enum Route {
    #[cfg(any(unix, installed_bootstrap))]
    Empty,
    #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
    Starting,
    Ready,
    Closed,
}
struct Session {
    root: PathBuf,
    workspace: String,
    generation: String,
    // Held across I/O only by the blocking worker. Page and honey handles
    // belong to this connection, so keep it until EOF or explicit teardown.
    channel: Mutex<Option<Channel>>,
    state: Mutex<State>,
    #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
    owned: Option<activation::Owner>,
    #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
    position: Option<position_pipe::Pipe>,
}
struct Channel {
    #[cfg(unix)]
    socket: UnixStream,
    #[cfg(windows)]
    socket: std::fs::File,
    limit: u32,
}
#[derive(Default)]
struct State {
    retired: bool,
    // Keep a shutdown handle even while idle. The worker can still own the
    // channel mutex just after it releases the state mutex to return a result.
    #[cfg(unix)]
    shutdown: Option<UnixStream>,
    pending: BTreeMap<String, Pending>,
}

impl State {
    fn retire(&mut self) {
        self.retired = true;
        self.pending.clear();
        #[cfg(unix)]
        if let Some(socket) = self.shutdown.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // A prepared worker owns an Arc<Session>, but never owns the grant.
        // Retire it even if the native window callback was not delivered.
        self.disconnect();
    }
}
#[derive(Default)]
struct Pending {
    cancelled: bool,
    // A cancel is sent on this socket only AFTER the request frame.
    #[cfg(unix)]
    writer: Option<(UnixStream,u32)>,
    #[cfg(unix)]
    ack: bool,
    #[cfg(windows)]
    started: Option<std::time::Instant>,
}

impl Bridge {
    fn valid(root:&std::path::Path,workspace:&str)->bool {
        root.is_absolute() && !workspace.trim().is_empty() && workspace.len() <= 256
            && !workspace.chars().any(char::is_control)
    }
    fn ready(session:Arc<Session>)->Self {
        Self { session:OnceLock::from(session), route:Mutex::new(Route::Ready) }
    }
    #[cfg(unix)]
    pub(crate) fn configured(root:Option<PathBuf>,workspace:Option<String>)->Self {
        let route=match (root,workspace) {
            (Some(root),Some(workspace)) if Self::valid(&root,&workspace) =>
                return Self::ready(Arc::new(Session::new(root,workspace))),
            (None,None)=>Route::Empty,
            _=>Route::Closed,
        };
        Self { session:OnceLock::new(), route:Mutex::new(route) }
    }
    fn active(&self)->Option<&Arc<Session>> {
        if *self.route.lock().ok()? != Route::Ready { return None; }
        let session = self.session.get()?;
        #[cfg(installed_bootstrap)]
        if session.owned.is_some() && session.live_pid().is_err() {
            self.disconnect();
            return None;
        }
        Some(session)
    }
    #[cfg(installed_bootstrap)]
    pub(crate) fn management_root(&self) -> Option<(&std::path::Path, &str, &str)> {
        let session = self.active()?;
        // The private position grant is exclusive. Never discover a second
        // management route from a path supplied by the page or a saved profile.
        if session.position.is_some() { return None; }
        let (workspace, generation) = self.grant()?;
        Some((&session.root, workspace, generation))
    }

    #[cfg(installed_bootstrap)]
    pub(crate) fn management_ready(&self, workspace: &str, generation: &str) -> bool {
        let Some(session) = self.active() else { return false };
        if self.grant() != Some((workspace, generation)) { return false; }
        // Explicit Linux routes are normally lazy. Authenticate context before
        // enabling management, just as macOS and Windows do at attachment.
        #[cfg(target_os = "linux")]
        if session.owned.is_none() && self.verify_existing_service(workspace).is_err() {
            return false;
        }
        (session.owned.is_none() || session.live_pid().is_ok())
            && self.grant() == Some((workspace, generation))
    }

    pub fn grant(&self) -> Option<(&str,&str)> {
        let s=self.active()?;
        (!s.state.lock().ok()?.retired).then_some((&s.workspace, &s.generation))
    }
    pub fn disconnect(&self) {
        *self.route.lock().unwrap_or_else(|e|e.into_inner())=Route::Closed;
        if let Some(session)=self.session.get() {session.retire()}
    }
    pub(crate) fn disconnect_if_current(&self, workspace: &str, generation: &str) -> Reply<()> {
        let session = self.session.get().ok_or(DENIED)?;
        {
            let mut route = self.route.lock().map_err(|_| DENIED)?;
            if *route != Route::Ready || session.workspace != workspace
                || session.generation != generation || session.state.lock().map_err(|_| DENIED)?.retired
            {
                return Err(DENIED);
            }
            // Claim the route once, before closing transports outside the mutex.
            *route = Route::Closed;
        }
        session.retire();
        Ok(())
    }
    // Reserve the ID synchronously so a cancellation also reaches work
    // waiting for a blocking thread. Both closures own all their inputs.
    pub(crate) fn prepare_read(&self,frame:Value)->Reply<impl FnOnce()->Reply<Value> + Send + 'static + use<>> {
        let s=self.active().cloned().ok_or(DENIED)?;
        let req=s.register(frame)?;
        Ok(move||s.run(req))
    }
    #[cfg(unix)]
    pub(crate) fn prepare_cancel(&self,id:String)->Reply<impl FnOnce()->Reply<()> + Send + 'static + use<>> {
        let s=self.active().cloned().ok_or(DENIED)?;
        let writer=s.interrupt(&id)?;
        Ok(move|| {
            let Some((mut socket,limit))=writer else {return Ok(())};
            let request=Request{id:"cancel".into(),op:"cancel".into(),args:json!({"request_id":id})};
            write_frame(&mut socket,&request,limit).map_err(|_|{
                let _=socket.shutdown(Shutdown::Both);
                OFFLINE
            })
        })
    }
}

impl Session {
    fn new(root:PathBuf,workspace:String)->Self {
        Self {
            root, workspace,
            generation: format!("{}-{}", std::process::id(), NEXT.fetch_add(1,Ordering::Relaxed)),
            channel:Mutex::default(), state:Mutex::default(),
            #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
            owned:None,
            #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
            position:None,
        }
    }
    fn retire(&self) {
        self.state.lock().unwrap_or_else(|err| err.into_inner()).retire();
        if let Ok(mut current)=self.channel.try_lock() { *current=None; }
        #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
        self.stop_owned();
    }
    fn register(&self,frame:Value)->Reply<Request>{
        let req:Request=serde_json::from_value(frame).map_err(|_|"BAD_FRAME")?;
        if !crate::policy::request_id(&req.id) {
            return Err("BAD_FRAME")
        }
        if !crate::policy::allows_operation(&req.op)
            || req.args["workspace"]!=self.workspace
            || (req.op!="context" && req.args.get("release").is_none()) {
            return Err(DENIED)
        }
        let plan=PLAN.get_or_init(||Plan::embedded().ok()).as_ref().ok_or(OFFLINE)?;
        let permissions=BTreeSet::from([Permission::Read]);
        let scope=Scope{workspace:&self.workspace,permissions:&permissions};
        // Only the daemon knows which releases exist and are authorized.
        req.validate(&scope,|_,_|true,plan).map_err(|e|match e{
            Error::Forbidden=>DENIED,_=>"BAD_QUERY"
        })?;
        if serde_json::to_vec(&req).map_err(|_|"BAD_FRAME")?.len()>MAX_FRAME as usize {return Err("BAD_FRAME")}
        let mut state=self.state.lock().map_err(|_|DENIED)?;
        if state.retired {return Err(DENIED)}
        if state.pending.contains_key(&req.id) {return Err("DUPLICATE_REQUEST")}
        if state.pending.len()>=16 {return Err("BUSY")}
        state.pending.insert(req.id.clone(),Pending{
            #[cfg(windows)]
            started:Some(std::time::Instant::now()),
            ..Pending::default()
        });
        Ok(req)
    }
    #[cfg(unix)]
    fn interrupt(&self,id:&str)->Reply<Option<(UnixStream,u32)>> {
        let mut state=self.state.lock().map_err(|_|DENIED)?;
        if state.retired {return Err(DENIED)}
        let Some(slot)=state.pending.get_mut(id) else {return Ok(None)};
        if slot.cancelled {return Ok(None)}
        slot.cancelled=true;
        if let Some((writer,limit))=&slot.writer {
            let duplicate=writer.try_clone().map_err(|_|{
                let _=writer.shutdown(Shutdown::Both);
                OFFLINE
            })?;
            slot.ack=true;
            return Ok(Some((duplicate,*limit)))
        }
        Ok(None)
    }
    #[cfg(unix)]
    fn run(&self,req:Request)->Reply<Value> {
        let mut current=self.channel.lock().map_err(|_|OFFLINE)?;
        let response=self.exchange(&req,&mut current);
        let mut state=self.state.lock().map_err(|_|DENIED)?;
        if matches!(response,Err("FORBIDDEN"|"UNAUTHORIZED")) {state.retire();}
        if state.retired {
            *current=None;
            drop(state);
            drop(current);
            #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
            self.stop_owned();
            return Err(DENIED)
        }
        if response.is_err() {
            state.shutdown = None;
            *current=None;
        }
        let slot=state.pending.remove(&req.id).ok_or(DENIED)?;
        if slot.cancelled {return Ok(json!({"id":req.id,"error":"CANCELLED"}))}
        response
    }
    #[cfg(unix)]
    fn exchange(&self,req:&Request,current:&mut Option<Channel>)->Reply<Value>{
        {
            let state=self.state.lock().map_err(|_|DENIED)?;
            if state.retired {return Err(DENIED)}
            if state.pending.get(&req.id).ok_or(DENIED)?.cancelled {return Ok(Value::Null)}
        }
        if current.is_none(){
            let socket=Instance::connect(&self.root).map_err(|e|match e.kind(){
                std::io::ErrorKind::PermissionDenied=>DENIED,_=>OFFLINE
            })?.into_stream();
            #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
            self.verify_peer(&socket)?;
            let timeout=Some(Duration::from_secs(30));
            socket.set_read_timeout(timeout).and_then(|_|socket.set_write_timeout(timeout)).map_err(|_|OFFLINE)?;
            *current=Some(Channel{socket,limit:0});
        }
        let channel=current.as_mut().ok_or(OFFLINE)?;
        let socket=&mut channel.socket;
        {
            let mut state=self.state.lock().map_err(|_|DENIED)?;
            if state.retired {return Err(DENIED)}
            if state.shutdown.is_none() {
                state.shutdown=Some(socket.try_clone().map_err(|_|OFFLINE)?);
            }
        }
        if channel.limit==0 {
            write_frame(socket,&Hello{protocol:VERSION,max_frame:MAX_FRAME},256).map_err(|_|OFFLINE)?;
            let reply:Hello=read_frame(socket,256).map_err(|_|OFFLINE)?;
            if reply.max_frame>MAX_FRAME {return Err("BAD_PROTOCOL")}
            channel.limit=reply.negotiate(true).map_err(|_|"BAD_PROTOCOL")?.max_frame;
        }
        let limit=channel.limit;
        {
            let state=self.state.lock().map_err(|_|DENIED)?;
            if state.retired {return Err(DENIED)}
            if state.pending.get(&req.id).ok_or(DENIED)?.cancelled {return Ok(Value::Null)}
        }
        write_frame(socket,req,limit).map_err(|_|OFFLINE)?;
        {
            let mut state=self.state.lock().map_err(|_|DENIED)?;
            if state.retired {return Err(DENIED)}
            let slot=state.pending.get_mut(&req.id).ok_or(DENIED)?;
            if slot.cancelled {return Err("CANCELLED")}
            slot.writer=Some((socket.try_clone().map_err(|_|OFFLINE)?,limit));
        }
        let first:Response=read_frame(socket,limit).map_err(|_|OFFLINE)?;
        let ack={
            let mut state=self.state.lock().map_err(|_|DENIED)?;
            let slot=state.pending.get_mut(&req.id).ok_or(DENIED)?;
            slot.writer=None;
            slot.ack
        };
        // Drain both replies, in either order, before reusing the stream.
        let reply=if ack {
            let second:Response=read_frame(socket,limit).map_err(|_|OFFLINE)?;
            let (reply,control)=if first.id()==req.id {(first,second)}else{(second,first)};
            if control.id()!="cancel" {return Err("BAD_FRAME")}
            match control {
                Response::Success{result,..} if result["cancelled"].is_boolean()=>(),
                Response::Failure{error:Error::Forbidden|Error::Unauthorized,..}=>return Err(DENIED),
                _=>return Err("BAD_FRAME")
            }
            reply
        }else{first};
        checked(req,reply)
    }
}
#[cfg(any(windows, installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
fn context_ids(result: &Value) -> bool {
    fn natural(value: &Value) -> bool {
        value.as_str().is_some_and(|n| n == "0" || (!n.is_empty() && !n.starts_with('0')
            && n.bytes().all(|b| b.is_ascii_digit())))
    }
    ["targets", "snapshots", "changes"].iter().all(|key|
        result[*key].as_array().is_some_and(|items| items.iter().all(natural)))
}
fn checked(req:&Request,reply:Response)->Reply<Value>{
    if reply.id()!=req.id {return Err("BAD_FRAME")}
    match reply {
        Response::Failure{error:Error::Unauthorized|Error::Forbidden,..}=>Err(DENIED),
        Response::Failure{id,error}=>Ok(json!({"id":id,"error":error})),
        Response::Success{id,result}=>{
            let fields=&CATALOG.operations.get(&req.op).ok_or("BAD_FRAME")?.output;
            let obj=result.as_object().ok_or("BAD_FRAME")?;
            if fields.len()!=obj.len() || !fields.iter().all(|k|obj.contains_key(k))
                || result["workspace"]!=req.args["workspace"]
                || result["release"].as_str().is_none_or(str::is_empty)
                || req.args.get("release").is_some_and(|r|r!=&result["release"])
                || result.get("rule_version").is_some_and(|v|v!="triai/1")
                || (req.op=="explain" && result["result"]["view"]!=req.args["view"]) {
                return Err("BAD_FRAME")
            }
            Ok(json!({"id":id,"result":result}))
        }
    }
}
#[cfg(all(test,unix))]
mod tests {
    use super::*;
    fn frame(id:&str)->Value {
        json!({"id":id,"op":"context","args":{"workspace":"w","release":"old"}})
    }
    fn result()->Value {
        json!({"workspace":"w","release":"old","targets":[],"snapshots":[],"changes":[],"rule_version":"triai/1"})
    }
    #[test]
    fn rejects_foreign_management_extra_and_unsigned_routes() {
        let s=Session::new(PathBuf::from("/unused"),"w".into());
        assert!(Bridge::configured(None,None).grant().is_none());
        for (path,value) in [
            ("/args/workspace","other"),("/op","workspace_get"),("/id","01")
        ] {
            let mut f=frame("1");
            *f.pointer_mut(path).unwrap()=json!(value);
            assert!(s.register(f).is_err());
        }
        let mut f=frame("2");
        f["args"]["path"]=json!("/secret");
        assert!(s.register(f).is_err());
        let req=s.register(frame("3")).unwrap();
        assert_eq!(s.register(frame("3")).unwrap_err(),"DUPLICATE_REQUEST");
        assert!(s.interrupt("3").unwrap().is_none());
        assert_eq!(s.run(req).unwrap(),json!({"id":"3","error":"CANCELLED"}));
        let queued=s.register(frame("4")).unwrap();
        s.retire();
        assert_eq!(s.run(queued),Err(DENIED));
        assert!(s.register(frame("5")).is_err());
    }
    #[test]
    fn never_forwards_wrong_pin_id_or_unexpected_content(){
        let req=serde_json::from_value(frame("37")).unwrap();
        for key in ["workspace","release","rule_version","extra"] {
            let mut value=result();
            value[key]=json!("unexpected");
            assert_eq!(checked(&req,Response::Success{id:"37".into(),result:value}),Err("BAD_FRAME"));
        }
        assert_eq!(checked(&req,Response::Success{id:"36".into(),result:result()}),Err("BAD_FRAME"));
    }
    #[test]
    fn destroying_window_interrupts_handshake_and_invalidates_queued_work(){
        use std::io::Read;
        let (client,mut server)=UnixStream::pair().unwrap();
        for socket in [&client,&server] {
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        let session=Arc::new(Session::new(PathBuf::from("/unused"),"w".into()));
        *session.channel.lock().unwrap()=Some(Channel{socket:client,limit:0});
        let bridge=Bridge::ready(session.clone());
        let queued=bridge.prepare_read(frame("2")).unwrap();
        let worker=std::thread::spawn(bridge.prepare_read(frame("1")).unwrap());
        // Do not answer the handshake. Teardown must unblock the worker even
        // while it owns the connection mutex, without waiting for a timeout.
        let _:Hello=read_frame(&mut server,256).unwrap();
        bridge.disconnect();
        bridge.disconnect();
        assert_eq!(server.read(&mut [0]).unwrap(),0);
        assert_eq!(worker.join().unwrap(),Err(DENIED));
        assert_eq!(queued(),Err(DENIED));
        assert!(session.state.lock().unwrap().pending.is_empty());
        assert!(bridge.grant().is_none());
    }

    #[test]
    fn shutdown_reaches_idle_peer_even_if_channel_lock_is_still_held() {
        use std::io::Read;
        let (client,mut server)=UnixStream::pair().unwrap();
        for socket in [&client,&server] {
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        let session=Arc::new(Session::new(PathBuf::from("/unused"),"w".into()));
        *session.channel.lock().unwrap()=Some(Channel{socket:client,limit:MAX_FRAME});
        let bridge=Bridge::ready(session.clone());
        let worker=std::thread::spawn(bridge.prepare_read(frame("1")).unwrap());
        let req:Request=read_frame(&mut server,MAX_FRAME).unwrap();
        let reply=Response::Success{id:req.id,result:result()};
        write_frame(&mut server,&reply,MAX_FRAME).unwrap();
        assert_eq!(worker.join().unwrap().unwrap(),json!({"id":"1","result":result()}));
        // Reproduce the interval between releasing state and releasing channel.
        let channel=session.channel.lock().unwrap();
        assert!(channel.is_some());
        bridge.disconnect();
        assert_eq!(server.read(&mut [0]).unwrap(),0);
        drop(channel);
    }

    #[test]
    fn dropped_window_cannot_leave_prepared_requests_alive() {
        let bridge=Bridge::configured(Some(PathBuf::from("/unused")),Some("w".into()));
        let queued=bridge.prepare_read(frame("5")).unwrap();
        drop(bridge);
        assert_eq!(queued(),Err(DENIED));
    }

    #[test]
    fn cancel_ack_is_drained_even_when_result_arrives_first(){
        for ack_first in [false,true] {
            let (client,server)=UnixStream::pair().unwrap();
            for socket in [&client,&server] {
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            }
            let s=Arc::new(Session::new(PathBuf::from("/unused"),"w".into()));
            *s.channel.lock().unwrap()=Some(Channel{socket:client,limit:0});
            let bridge=Bridge::ready(s.clone());
            let req=s.register(frame("7")).unwrap();
            let running=s.clone();
            let worker=std::thread::spawn(move||running.run(req));
            let (mut input,mut output)=triai_daemon::transport::accept(server.try_clone().unwrap(),server,true,|_|{}).unwrap();
            assert_eq!(input.receive().unwrap().id,"7");
            let deadline=std::time::Instant::now()+Duration::from_secs(3);
            while s.state.lock().unwrap().pending["7"].writer.is_none() {
                assert!(std::time::Instant::now()<deadline);
                std::thread::yield_now();
            }
            bridge.prepare_cancel("7".into()).unwrap()().unwrap();
            let control=input.receive().unwrap();
            assert_eq!(control.op,"cancel");
            assert_eq!(control.args,json!({"request_id":"7"}));
            let ack=Response::Success{id:control.id,result:json!({"cancelled":false})};
            let late=Response::Success{id:"7".into(),result:result()};
            if ack_first {output.respond(&ack).unwrap()}
            output.respond(&late).unwrap();
            if !ack_first {output.respond(&ack).unwrap()}
            assert_eq!(worker.join().unwrap().unwrap(),json!({"id":"7","error":"CANCELLED"}));
            let req=s.register(frame("8")).unwrap();
            let worker=std::thread::spawn(move||s.run(req));
            assert_eq!(input.receive().unwrap().id,"8");
            output.respond(&Response::Success{id:"8".into(),result:result()}).unwrap();
            assert_eq!(worker.join().unwrap().unwrap(),json!({"id":"8","result":result()}));
        }
    }
    #[test]
    fn local_transport_pins_release_and_revokes_without_body(){
        use std::{fs,os::unix::fs::PermissionsExt};
        let dir=tempfile::tempdir_in("/tmp").unwrap();
        fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
        let host=Instance::acquire(dir.path()).unwrap();
        let s=Session::new(dir.path().to_owned(),"w".into());
        let one=s.register(frame("37")).unwrap();
        let two=s.register(frame("38")).unwrap();
        let worker=std::thread::spawn(move||{
            let socket=host.accept().unwrap().into_stream();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let(mut input,mut output)=triai_daemon::transport::accept(socket.try_clone().unwrap(),socket,true,|_|{}).unwrap();
            for id in ["37","38"] {
                let req=input.receive().unwrap();
                assert_eq!(serde_json::to_value(req).unwrap(),frame(id));
                let reply=if id=="37" {
                    Response::Success{id:id.into(),result:result()}
                }else{
                    Response::Failure{id:id.into(),error:Error::Forbidden}
                };
                output.respond(&reply).unwrap();
            }
        });
        assert_eq!(s.run(one).unwrap(),json!({"id":"37","result":result()}));
        assert_eq!(s.run(two),Err(DENIED));
        assert!(s.register(frame("39")).is_err());
        worker.join().unwrap();
    }
}
