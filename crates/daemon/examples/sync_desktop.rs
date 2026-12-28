//! Linux fixture for tests/sync_release.rs. Build without native features.
//! Only an authenticated management socket supplies the repository identity.
#[cfg(target_os="linux")]
mod fixture{
    use serde_json::{Value,json};
    use std::{
        collections::BTreeMap,env,fs,io::Write,net::Shutdown,os::unix::fs::{MetadataExt,OpenOptionsExt},
        path::{Path,PathBuf},sync::mpsc,thread,time::{Duration,Instant},
    };
    use triai_daemon::{
        protocol::{Error,Request,Response,local::{LocalInput,LocalOutput}},
        repository_sync::{OP,Selection,Status,port::Client},
    };

    fn private_fixture()->PathBuf{
        let image=env::current_exe().unwrap();
        assert_eq!(image.file_name().unwrap(),"sync-desktop-fixture");
        let root=image.parent().unwrap();
        let dir=fs::symlink_metadata(root).unwrap();
        assert!(dir.is_dir()&&dir.mode()&0o7777==0o700);
        assert_eq!(dir.uid(),rustix::process::geteuid().as_raw());
        let marker=fs::symlink_metadata(root.join(".sync-test")).expect("missing test sentinel");
        assert!(marker.is_file()&&marker.uid()==dir.uid()&&marker.nlink()==1);
        for key in ["LD_LIBRARY_PATH","LD_PRELOAD"]{
            assert!(env::var_os(key).is_none(),"unexpected inherited {key}");
        }
        for name in ["first.json","second.json","revoked.ok","resumed.json"]{
            assert!(fs::symlink_metadata(root.join(name)).is_err_and(|e|e.kind()==std::io::ErrorKind::NotFound));
        }
        root.to_owned()
    }

    fn record(root:&Path,name:&str,bytes:&[u8]){
        let pending=root.join(format!(".{name}.pending"));
        let mut file=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&pending).unwrap();
        file.write_all(bytes).unwrap();
        file.sync_all().unwrap();
        fs::rename(pending,root.join(name)).unwrap();
    }

    struct Desktop{
        client:Client,
        revisions:BTreeMap<String,String>,
        next:u64,
        deadline:Instant,
    }
    impl Desktop{
        fn call(&mut self,mut args:Value)->Result<Response,Error>{
            assert!(Instant::now()<self.deadline,"management fixture timed out");
            self.next+=1;
            args["workspace"]=json!("ws");
            args["repository"]=json!(self.client.repository());
            self.client.call(Request{id:self.next.to_string(),op:OP.into(),args})
        }
        fn change(&mut self,args:Value)->Status{
            match self.call(args).expect("management exchange"){
                Response::Success{result,..}=>serde_json::from_value(result).unwrap(),
                Response::Failure{error,..}=>panic!("management action refused: {error:?}"),
            }
        }
        fn status(&mut self)->Status{self.change(json!({"action":"status"}))}
        fn denied(&mut self,args:Value,want:Error){
            assert!(matches!(self.call(args),Ok(Response::Failure{error,..}) if error==want));
        }

        fn published(&mut self,previous:Option<&Status>)->Status{
            loop{
                let state=self.status();
                assert_eq!(state.default_tracking.as_deref(),Some("trunk"));
                assert!(state.enabled&&!state.paused);
                assert_eq!(state.branches.len(),1);
                let branch=&state.branches[0];
                assert_eq!(branch.tracking,"trunk");
                assert_eq!(branch.selection,Selection::Branch("main".into()));
                assert_eq!(branch.profile,"standard");
                assert_eq!(branch.dependencies,"base");
                // A resumed job may still be queued until the scheduler claims it.
                if !state.manual_pending&&!state.running&&!branch.missing&&branch.failure.is_none()
                    &&branch.release.is_some()&&branch.published_commit.is_some()
                    &&branch.published_commit==branch.remote_commit&&branch.last_success.is_some()
                    &&previous.is_none_or(|old|{
                        let before=&old.branches[0];
                        before.published_commit!=branch.published_commit&&before.release!=branch.release
                    }){
                    return state
                }
                thread::sleep(Duration::from_millis(50));
            }
        }

        fn jobs(&mut self)->Vec<String>{
            let LocalOutput::Jobs{job_ids}=self.client.jobs(LocalInput::Jobs{workspace:"ws".into()}).unwrap()
                else{panic!("expected job list")};
            job_ids
        }

        fn events(&mut self,id:&str,after:u64)->(u64,Vec<String>,bool){
            let LocalOutput::JobEvents{sequence,events,gap}=self.client.jobs(LocalInput::JobEvents{
                workspace:"ws".into(),job_id:id.into(),after:after.to_string(),
            }).unwrap() else{panic!("expected job events")};
            let end=sequence.parse::<u64>().unwrap();
            if gap{assert_eq!(events.len(),1)}else{assert_eq!(end,after+events.len() as u64)}
            let phases=events.iter().enumerate().map(|(offset,event)|{
                let item:Value=serde_json::from_str(event).unwrap();
                let expected=if gap{end}else{after+offset as u64+1};
                assert_eq!(item["sequence"],expected.to_string());
                assert_eq!(item["reset"],gap);
                assert_eq!(item["revision"],self.revisions[id]);
                item["phase"].as_str().unwrap().to_owned()
            }).collect();
            (end,phases,gap)
        }

        fn queue(&mut self,root:&Path){
            let initial=self.status();
            assert!(initial.branches.is_empty()&&initial.default_tracking.is_none());
            assert_eq!(initial.interval_seconds,3600);
            let mut track=json!({"action":"track","tracking":"trunk","selection":{"branch":"main"},
                "profile":"standard","dependencies":"base","revision":initial.revision});
            let mut forbidden=track.clone();
            forbidden["profile"]=json!("unapproved");
            self.denied(forbidden,Error::Forbidden);
            let mut stale=track.clone();
            stale["revision"]=json!("0");
            self.denied(stale,Error::StaleParent);
            self.denied(json!({"action":"status","caller":"desktop"}),Error::BadQuery);
            assert_eq!(self.status(),initial);
            // Hold the scheduler while testing cancellation. The retry
            // remains queued across a complete desktop process replacement.
            let paused=self.change(json!({"action":"configure","revision":initial.revision,
                "enabled":true,"paused":true,"interval_seconds":3600}));
            track["revision"]=json!(paused.revision);
            let tracked=self.change(track);
            let pending=self.change(json!({"action":"sync","revision":tracked.revision}));
            assert!(pending.manual_pending&&pending.paused&&!pending.running);
            let [old]:[String;1]=self.jobs().try_into().unwrap();
            self.revisions.insert(old.clone(),pending.revision);
            assert_eq!(self.events(&old,0),(1,vec!["queued".to_owned()],false));
            let cancel=|workspace:&str|LocalInput::JobCancel{workspace:workspace.into(),job_id:old.clone()};
            assert!(matches!(self.client.jobs(cancel("other")),Err(Error::Forbidden)));
            assert_eq!(self.events(&old,1),(1,vec![],false));
            assert!(matches!(self.client.jobs(cancel("ws")),Ok(LocalOutput::JobCancel{cancelled:true})));
            assert_eq!(self.events(&old,1),(2,vec!["cancelled".to_owned()],false));
            let retry=LocalInput::JobRetry{workspace:"ws".into(),job_id:old.clone()};
            let LocalOutput::JobRetry{job_id}=self.client.jobs(retry).unwrap() else{panic!("retry failed")};
            assert_ne!(old,job_id);
            let revision=self.status().revision;
            self.revisions.insert(job_id.clone(),revision.clone());
            let (sequence,phases,gap)=self.events(&job_id,0);
            assert!(!gap);
            assert_eq!(phases,["queued"]);
            record(root,"cursor.json",&serde_json::to_vec(&json!({
                "cancelled":old,"active":job_id,"after":sequence,"revision":revision,
            })).unwrap());
        }

        fn run(&mut self,root:&Path){
            let cursor=root.join("cursor.json");
            let meta=match fs::symlink_metadata(&cursor){
                Ok(meta)=>meta,
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{self.queue(root);return}
                Err(e)=>panic!("invalid cursor: {e}"),
            };
            assert!(meta.is_file()&&meta.nlink()==1&&meta.uid()==rustix::process::geteuid().as_raw()
                &&meta.mode()&0o7777==0o600&&meta.len()<=4096);
            let saved:Value=serde_json::from_slice(&fs::read(cursor).unwrap()).unwrap();
            let old=saved["cancelled"].as_str().unwrap();
            let active=saved["active"].as_str().unwrap();
            let after=saved["after"].as_u64().unwrap();
            let revision=saved["revision"].as_str().unwrap();
            self.revisions.insert(active.into(),revision.into());
            let ids=self.jobs();
            assert!(ids.iter().any(|id|id==old)&&ids.iter().any(|id|id==active));
            assert_eq!(self.events(active,after),(after,vec![],false));
            assert!(matches!(self.client.jobs(LocalInput::JobRetry{workspace:"ws".into(),job_id:old.into()}),
                Err(Error::StaleParent)));
            assert!(matches!(self.client.jobs(LocalInput::JobCancel{workspace:"ws".into(),job_id:old.into()}),
                Ok(LocalOutput::JobCancel{cancelled:false})));
            assert!(matches!(self.client.jobs(LocalInput::JobEvents{
                workspace:"ws".into(),job_id:active.into(),after:(after+1).to_string(),
            }),Err(Error::BadCursor)));
            let pending=self.status();
            assert!(pending.manual_pending&&pending.paused&&!pending.running);
            assert_eq!(pending.revision,revision);
            self.change(json!({"action":"configure","revision":pending.revision,
                "enabled":true,"paused":false,"interval_seconds":3600}));
            let first=self.published(None);
            let (end,tail,gap)=self.events(active,after);
            assert!(!gap);
            assert_eq!(tail,["capturing","analyzing","merging","committing","completed"]);
            assert_eq!(self.events(active,end),(end,vec![],false));
            assert_eq!(self.events(old,2),(2,vec![],false));
            record(root,"resumed.json",&serde_json::to_vec(&json!({
                "active":active,"after":after,"through":end,"phases":tail,"revision":revision,
            })).unwrap());
            record(root,"first.json",&serde_json::to_vec(&first).unwrap());
            let changed=self.change(json!({"action":"configure","revision":first.revision,
                "enabled":true,"paused":false,"interval_seconds":1}));
            assert_eq!(changed.interval_seconds,1);
            // No manual sync. The new publication must come from the timer.
            let second=self.published(Some(&first));
            assert_eq!(second.interval_seconds,1);
            record(root,"second.json",&serde_json::to_vec(&second).unwrap());
            loop{
                thread::sleep(Duration::from_millis(50));
                match self.call(json!({"action":"status"})){
                    Ok(Response::Success{..})=>continue,
                    Err(Error::BadFrame|Error::Forbidden)|Ok(Response::Failure{error:Error::Forbidden,..})=>break,
                    _=>panic!("unexpected management failure before revocation"),
                }
            }
            assert!(Instant::now()<self.deadline,"timeout cannot certify revocation");
            assert!(self.call(json!({"action":"status"})).is_err(),"revoked connection revived");
            assert!(self.client.jobs(LocalInput::Jobs{workspace:"ws".into()}).is_err());
            record(root,"revoked.ok",b"ok");
        }
    }

    pub fn run(){
        let root=private_fixture();
        assert_eq!(env::var("TRIAI_WORKSPACE").unwrap(),"ws");
        let deadline=Instant::now()+Duration::from_secs(60);
        let client=Client::inherited("ws").expect("desktop identity check");
        assert_eq!(client.repository(),"repo");
        let socket=client.shutdown_handle().unwrap();
        let (stop,wait)=mpsc::channel();
        let watchdog=thread::spawn(move||{
            if matches!(wait.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                Err(mpsc::RecvTimeoutError::Timeout)){
                let _=socket.shutdown(Shutdown::Both);
            }
        });
        Desktop{client,revisions:BTreeMap::new(),next:0,deadline}.run(&root);
        stop.send(()).unwrap();
        watchdog.join().unwrap();
    }
}

#[cfg(target_os="linux")]
fn main(){fixture::run()}

#[cfg(not(target_os="linux"))]
fn main(){panic!("repository management fixture requires Linux")}
