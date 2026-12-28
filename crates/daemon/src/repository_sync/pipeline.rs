//! One repository, one scheduler, and one private catalog per approved
//! (tracking ID, root selector). The host grants each catalog and mirror;
//! requests cannot provide a path, analyzer, target database or credentials.
use super::{
    Backend,backend::Manager,driver::{Authorization,Driver,IndexTask},publisher::{Publisher,Staged},
};
use crate::protocol::Error;
use std::{collections::{BTreeMap,BTreeSet},sync::Arc,time::{Duration,Instant}};
use triai_analysis::workspace::{
    mirror::GitMirror,sync::{Failure,Mode,Plan},sync_build::Builder,sync_language::SourceIndex,
};
use triai_core::{package::{EvidenceVerifier,Package},session::Grant,workspace::Mount};
use triai_store::catalog::{Catalog,commit::Native};

const RULES:&str="triai/1";
pub mod language;

pub enum Engine {
    Capture(Builder),
    Language(Arc<language::Installation>),
}

pub struct Destination<V>{
    pub store:Arc<Native<V>>,
    pub grant:Grant,
}
pub type Targets<V>=BTreeMap<(String,Mount),Destination<V>>;

/// A trusted, host-supplied adapter. Check the live predicate before committing
/// or exposing derived data. There is no write grant in this callback.
pub type Indexer=Box<dyn FnMut(&str,&IndexTask,&Package,&dyn Fn()->bool)->Result<(),Failure>+Send>;

fn index_release<V:EvidenceVerifier+Send+Sync>(
    store:&Native<V>,workspace:&str,task:&IndexTask,authorize:&Authorization,index:&mut Indexer,
)->Result<(),Failure>{
    authorize().map_err(|_|Failure::Unauthorized)?;
    let grant=store.connect("repository-index".into()).map_err(|_|Failure::Build)?;
    let result=(||{
        let pin=store.pin(&grant,&task.release,RULES,Instant::now()+Duration::from_secs(300))
            .map_err(|_|Failure::Cancelled)?;
        let live=||authorize().is_ok() &&
            pin.revision(&grant).is_ok_and(|r|r.target.fingerprint==task.fingerprint) &&
            store.current(&grant).is_ok_and(|head|head.as_ref()==Some(&task.release));
        if !live(){return Err(Failure::Cancelled)}
        let package=store.read(&grant,&pin).map_err(|_|Failure::Build)?;
        if package.release!=task.release||package.schema!=RULES{return Err(Failure::Invalid)}
        if !live(){return Err(Failure::Cancelled)}
        let outcome=index(workspace,task,&package,&live);
        authorize().map_err(|_|Failure::Unauthorized)?;
        if !live(){return Err(Failure::Cancelled)}
        outcome
    })();
    store.revoke(&grant).map_err(|_|Failure::Build)?;
    result
}

#[cfg(feature="search-text")]
fn text_partition(
    workspace:&str,p:&Package,build:String,spans:Vec<triai_search::chunks::Span>,
)->Result<(triai_search::chunks::Corpus,triai_core::search::TextConfig),Failure>{
    use sha2::{Digest,Sha256};
    use triai_core::search::{Scope,TextConfig};
    use triai_search::{chunks::{Corpus,Span},text::TOKENIZER};
    #[derive(serde::Serialize)]
    struct Selection<'a>{release:&'a str,build:&'a str,spans:&'a [Span]}
        let entities:BTreeSet<_>=p.dictionary.iter().map(|d|&d.0).collect();
        if build.trim().is_empty()||spans.is_empty()||
            spans.iter().any(|s|!entities.contains(&s.entity)){return Err(Failure::Invalid)}
        let spec=Selection{release:&p.release,build:&build,spans:&spans};
        let generation=format!("{:x}",Sha256::digest(serde_json::to_vec(&spec).map_err(|_|Failure::Invalid)?));
        let scope=Scope{workspace:workspace.into(),release:p.release.clone(),build,rules:p.schema.clone(),
            manifest:format!("{:x}",Sha256::digest(serde_json::to_vec(p).map_err(|_|Failure::Invalid)?))};
        let corpus=Corpus::build(&scope,p,"policy/1",4096,spans).map_err(|_|Failure::Invalid)?;
        let cfg=TextConfig{tokenizer:TOKENIZER.into(),chunker:corpus.chunker().into(),generation};
        Ok((corpus,cfg))
}

/// The selector is trusted host policy, not a request. Use the same generation
/// identity as the standalone daemon's text_search selection for offline reopen.
#[cfg(feature="search-text")]
pub fn text_index(
    catalog:triai_search::catalog::Catalog,
    mut select:impl FnMut(&IndexTask,&Package)->Result<(String,Vec<triai_search::chunks::Span>),Failure>+Send+'static,
)->Indexer{
    use triai_search::text::Text;
    Box::new(move|workspace,task,p,live|{
        if !live(){return Err(Failure::Unauthorized)}
        let (build,spans)=select(task,p)?;
        let (corpus,cfg)=text_partition(workspace,p,build,spans)?;
        if !live(){return Err(Failure::Unauthorized)}
        if Text::open(&catalog,&corpus,&cfg).is_err(){
            Text::build_checked(&catalog,&corpus,&cfg,live).map_err(|_|Failure::Build)?;
        }
        if !live(){return Err(Failure::Unauthorized)}
        Ok(())
    })
}

enum Candidate{
    Installed(String),
    Pending(Box<Staged>, Option<language::Permit>, Option<Arc<SourceIndex>>),
}

fn route(plan:&Plan)->(String,Mount){
    (plan.id.clone(),plan.snapshot.inputs().root.clone())
}
fn error(e:Failure)->Error{
    match e{
        Failure::Unauthorized=>Error::Forbidden,
        Failure::Cancelled=>Error::Cancelled,
        Failure::Missing=>Error::NoRelease,
        Failure::Invalid=>Error::InvalidBase,
        Failure::Offline|Failure::Build=>Error::Internal,
    }
}

/// The host supplies a live authorization predicate for the whole registered
/// configuration. It is also called inside Native's final commit. It must not
/// call back into a catalog or driver. Retain separate read grants for queries.
pub fn start<V:EvidenceVerifier+Send+Sync+'static>(
    manager:Manager,mirror:GitMirror,builder:Builder,
    targets:Targets<V>,authorize:Authorization,
)->Result<Driver,Error>{
    start_inner(manager,mirror,Engine::Capture(builder),targets,authorize,None)
}

pub fn start_indexed<V:EvidenceVerifier+Send+Sync+'static>(
    manager:Manager,mirror:GitMirror,builder:Builder,
    targets:Targets<V>,authorize:Authorization,index:Indexer,
)->Result<Driver,Error>{
    start_inner(manager,mirror,Engine::Capture(builder),targets,authorize,Some(index))
}

pub(super) fn start_inner<V:EvidenceVerifier+Send+Sync+'static>(
    manager:Manager,mirror:GitMirror,mut builder:Engine,
    targets:Targets<V>,authorize:Authorization,index:Option<Indexer>,
)->Result<Driver,Error>{
    authorize()?;
    let status=manager.status()?;
    if targets.is_empty(){return Err(Error::Forbidden)}
    // Even unchanged plans skip the builder. Verify their existing pins on
    // startup, so an unrelated catalog cannot masquerade as a restored branch.
    for (tracking,branch) in &manager.state().branches{
        if !branch.tracked{continue}
        if let Engine::Language(host)=&builder {
            if !host.accepts(&branch.inputs){return Err(Error::Forbidden)}
        }
        let target=targets.get(&(tracking.clone(),branch.inputs.root.clone())).ok_or(Error::Forbidden)?;
        if let Some(head)=&branch.published{
            let pin=target.store.pin(&target.grant,&head.release,RULES,Instant::now()+Duration::from_secs(60))
                .map_err(|_|Error::NoRelease)?;
            let revision=pin.revision(&target.grant).map_err(|_|Error::Forbidden)?;
            if revision.target.fingerprint!=head.fingerprint||revision.target.generation>manager.state().generation{
                return Err(Error::ReplayMismatch)
            }
        }
    }
    let mut stores=BTreeSet::new();
    let mut routes=BTreeMap::new();
    let mut readers=BTreeMap::new();
    for ((id,mount),target) in targets{
        mount.validate().map_err(|_|Error::BadQuery)?;
        if mount.repository!=status.repository||!super::identity(&id)||!stores.insert(Arc::as_ptr(&target.store)){
            return Err(Error::Forbidden)
        }
        let check=authorize.clone();
        let expected=mount.clone();
        let language=match &builder {
            Engine::Language(host)=>Some(Arc::clone(host)),
            Engine::Capture(_)=>None,
        };
        if index.is_some(){readers.insert((id.clone(),mount.clone()),target.store.clone());}
        let publisher=Publisher::new(target.store,target.grant,status.workspace.clone(),
            status.repository.clone(),id.clone(),RULES.into(),move|plan|{
                plan.snapshot.inputs().root==expected&&check().is_ok()
                    && language.as_ref().is_none_or(|host|host.live(plan))
            }).map_err(error)?;
        routes.insert((id,mount),publisher);
    }
    let allowed=routes.keys().cloned().collect();
    let publish=Arc::new(routes);
    let build=Arc::clone(&publish);
    let syntax=match &builder {
        Engine::Capture(local)=>{
            let active=authorize.clone();
            local.syntax_verifier(move||active().is_ok())
        }
        Engine::Language(_)=>None,
    };
    // Keep one derived view per authorized route for this driver only.
    // A failed write or a stale job must not become the next baseline.
    let committed=Arc::new(std::sync::Mutex::new(
        BTreeMap::<(String,Mount),Arc<SourceIndex>>::new()));
    let parents=committed.clone();
    let build_candidate=move|plan:&Plan,mirror:&GitMirror,cancelled:&dyn Fn()->bool|{
        if cancelled(){return Err(Failure::Cancelled)}
        let target=build.get(&route(plan)).ok_or(Failure::Unauthorized)?;
        if let Some(release)=target.installed(plan)?{
            return Ok(Candidate::Installed(release))
        }
        let history=target.history(plan)?;
        let release=target.release(plan)?;
        let (package,permit,view)=match (&mut builder,syntax.as_ref()) {
            (Engine::Capture(local),Some(verifier))=>{
                let parent=parents.lock().ok().and_then(|cache|cache.get(&route(plan)).cloned())
                    .filter(|index|matches!(plan.mode,Mode::FastForward|Mode::InputsChanged)
                        && plan.previous.as_ref().is_some_and(|base|base.release==index.release
                            && base.fingerprint==index.snapshot));
                let update=local.build_with_index(plan,mirror.registry(),&history,&release,
                    verifier,parent.as_deref(),cancelled)?;
                // Open calls remain in the derived view. They never manufacture
                // a binding, require an SDK or block the verified syntax rows.
                (update.package,None,Some(Arc::new(update.index)))
            }
            (Engine::Capture(local),None)=>
                (local.build(plan,mirror.registry(),&history,&release,cancelled)?,None,None),
            (Engine::Language(host),_)=>{
                let (package,permit)=language::build(host,plan,mirror.registry(),&history,&release,cancelled)?;
                (package,Some(permit),None)
            }
        };
        if cancelled(){return Err(Failure::Cancelled)}
        Ok(Candidate::Pending(Box::new(target.stage(plan,package)?),permit,view))
    };
    let commit=move|plan:&Plan,candidate:Candidate|{
        let target=publish.get(&route(plan)).ok_or(Failure::Unauthorized)?;
        match candidate{
            Candidate::Installed(id)=>target.installed(plan)?.filter(|saved|*saved==id).ok_or(Failure::Cancelled),
            Candidate::Pending(staged,permit,view)=>{
                let release=target.publish_staged_if(plan,*staged,
                    ||permit.as_ref().is_none_or(|p|p.current(plan)))?;
                if let Some(index)=view.filter(|v|v.release==release && v.snapshot==plan.snapshot.fingerprint()){
                    if let Ok(mut cache)=committed.lock(){cache.insert(route(plan),index);}
                }
                Ok(release)
            }
        }
    };
    let driver=if let Some(mut index)=index{
        let check=authorize.clone();
        Driver::start_indexed(manager,mirror,build_candidate,commit,authorize,move|task|{
            let store=readers.get(&(task.tracking.clone(),task.mount.clone())).ok_or(Failure::Unauthorized)?;
            index_release(store,&status.workspace,task,&check,&mut index)
        })?
    }else{
        Driver::start_authorized(manager,mirror,build_candidate,commit,authorize)?
    };
    Ok(driver.with_routes(allowed))
}

/// Start the real watcher and background driver from the host registry.
/// Desktop access remains separate and must be explicitly opened by the host.
#[cfg(any(target_os="linux",target_os="macos",all(windows,target_arch="x86_64")))]
pub fn supervise<V:EvidenceVerifier+Send+Sync+'static>(
    store_root:&std::path::Path,registry_file:&std::path::Path,
    mirror:GitMirror,builder:Builder,targets:Targets<V>,
)->Result<super::host::Host,Error>{
    super::host::Host::start(store_root,registry_file,move|manager,authorize|{
        start(manager,mirror,builder,targets,authorize)
    })
}

#[cfg(all(test,any(target_os="linux",target_os="macos")))]
mod tests{
    use super::*;
    use super::super::{Action,Binding,Selection,Status,backend::Recipe};
    use std::{env,fs,os::unix::fs::PermissionsExt,path::{Path,PathBuf},process::Command,
        sync::atomic::{AtomicBool,Ordering},thread};
    use triai_analysis::workspace::{capture::File,sync_build::{FileSizes,FileSizeVerifier}};
    use triai_core::workspace::Inputs;
    use triai_store::{archive::Archive,catalog::Catalog};

    struct Repo{git:PathBuf,root:tempfile::TempDir}
    impl Repo{
        fn new()->Self{
            let git=env::split_paths(&env::var_os("PATH").unwrap())
                .map(|p|p.join("git")).find(|p|p.is_absolute()&&p.is_file()).unwrap();
            let root=tempfile::tempdir().unwrap();
            fs::set_permissions(root.path(),fs::Permissions::from_mode(0o700)).unwrap();
            let repo=Self{git,root};
            repo.run("",&["init","-q","--template=","-b","main","user"]);
            for body in ["first","second-version"]{
                fs::write(repo.path("user/one"),body).unwrap();
                repo.run("user",&["add","one"]);
                repo.run("user",&["commit","-qm",body]);
            }
            repo.run("",&["clone","--bare","--no-hardlinks","--quiet","user","remote.git"]);
            repo.run("remote.git",&["update-ref","refs/heads/main","main~1"]);
            fs::write(repo.path("user/one"),"unsaved").unwrap();
            repo
        }
        fn path(&self,name:&str)->PathBuf{self.root.path().join(name)}
        fn run(&self,dir:&str,args:&[&str])->String{
            let result=Command::new(&self.git).current_dir(self.path(dir)).env_clear()
                .env("PATH","/usr/bin:/bin").env("GIT_CONFIG_NOSYSTEM","1")
                .env("GIT_CONFIG_GLOBAL","/dev/null")
                .args(["-c","user.name=Fixture","-c","user.email=test@example.invalid",
                    "-c","core.autocrlf=false"]).args(args).output().unwrap();
            assert!(result.status.success(),"fixture operation failed at {}",args[0]);
            String::from_utf8(result.stdout).unwrap().trim().to_owned()
        }
        fn mirror(&self)->GitMirror{
            let mut mirror=GitMirror::new(&self.git).unwrap();
            mirror.grant_file("repo",&self.path("remote.git"),&self.path("mirror.git")).unwrap();
            mirror
        }
    }

    fn binding(name:&str)->Binding{
        Binding{tracking:"trunk".into(),selection:Selection::Branch(name.into()),
            profile:"standard".into(),dependencies:"base".into()}
    }
    fn mount()->Mount{binding("main").selection.mount("repo").unwrap()}
    fn manager(root:&Path)->Manager{
        let recipe=Recipe{profile:"standard".into(),dependencies:"base".into(),inputs:Inputs{
            workspace:"ws".into(),root:mount(),configuration:vec![1],producer:"git".into(),
            coverage:vec![1],dependencies:BTreeMap::new(),
        }};
        Manager::open(root,"ws","repo",3600,100,vec![recipe]).unwrap()
    }
    fn builder()->Builder{
        Builder::new(FileSizes::new(vec![File{slot:None,path:b"one".to_vec()}]))
    }
    fn catalog(root:&Path)->Arc<Native<FileSizeVerifier>>{
        let db=lbug::Database::new(root.join("catalog.lbug"),lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
            .throw_on_wal_replay_failure(true)).unwrap();
        let objects=root.join("objects");
        fs::create_dir_all(&objects).unwrap();
        Arc::new(Native::open(db,Archive::open(objects).unwrap(),FileSizeVerifier).unwrap())
    }
    fn targets(store:&Arc<Native<FileSizeVerifier>>)->Targets<FileSizeVerifier>{
        let grant=store.connect("writer".into()).unwrap();
        BTreeMap::from([(("trunk".into(),mount()),Destination{store:store.clone(),grant})])
    }
    fn wait(driver:&Driver,generation:&str)->Status{
        let end=Instant::now()+Duration::from_secs(60);
        loop{
            let s=driver.status().unwrap();
            if !s.running&&!s.manual_pending&&s.branches[0].generation==generation{
                assert_eq!(s.failure,None);
                assert!(s.branches[0].release.is_some());
                return s
            }
            assert!(Instant::now()<end,"repository pipeline timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(feature="search-text")]
    fn wait_index(driver:&Driver,generation:u64){
        use crate::protocol::{Scope,Permission,local::{LocalInput,LocalOutput}};
        let scope=Scope{workspace:"ws",permissions:&BTreeSet::from([Permission::Read])};
        let job_id=driver.generation_job(&scope,generation).unwrap().unwrap();
        let end=Instant::now()+Duration::from_secs(60);
        loop{
            let LocalOutput::JobEvents{events,gap,..}=driver.jobs(&scope,LocalInput::JobEvents{
                workspace:"ws".into(),job_id:job_id.clone(),after:"0".into(),
            }).unwrap() else{panic!("expected job events")};
            assert!(!gap);
            let phases=events.iter().map(|e|serde_json::from_str::<serde_json::Value>(e).unwrap()
                ["phase"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
            if phases.last().is_some_and(|s|s=="completed"){
                assert!(phases.windows(3).any(|w|w==["committing","indexing","completed"]));
                break
            }
            assert!(Instant::now()<end&&!phases.iter().any(|s|s=="failed"||s=="cancelled"),"{phases:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(feature="search-text")]
    #[test]
    fn published_pins_build_selected_text_and_revocation_stops_delivery(){
        use triai_search::{catalog::Catalog as TextCatalog,chunks::{Kind,Span},text::Text};
        use triai_core::{package::ObjectId,search::{Job,Source}};
        fn spans(p:&Package)->Vec<Span>{
            let (object,bytes)=p.objects.iter().find(|(id,_)|matches!(id,ObjectId::Number(_))).unwrap();
            let ObjectId::Number(id)=object else{panic!("expected a blob")};
            vec![Span{entity:id.clone(),kind:Kind::Document,object:object.clone(),lo:0,hi:bytes.len()}]
        }
        let repo=Repo::new();
        let root=repo.root.path();
        let mut host=manager(root);
        host.change_at(host.state().revision,Action::Track(binding("main")),100).unwrap();
        let store=catalog(root);
        let reader=store.connect("read".into()).unwrap();
        let approved=Arc::new(AtomicBool::new(true));
        let flag=approved.clone();
        let check:Authorization=Arc::new(move||flag.load(Ordering::Acquire).then_some(()).ok_or(Error::Forbidden));
        let text=TextCatalog::open(&repo.path("text")).unwrap();
        let index=text_index(text.clone(),|task,p|{
            assert_eq!(p.release,task.release);
            Ok(("standard".into(),spans(p)))
        });
        let mut driver=start_indexed(host,repo.mirror(),builder(),targets(&store),check.clone(),index).unwrap();
        let partition=|release:&str|{
            let pin=store.pin(&reader,release,RULES,Instant::now()+Duration::from_secs(300)).unwrap();
            let package=store.read(&reader,&pin).unwrap();
            let (corpus,cfg)=text_partition("ws",&package,"standard".into(),spans(&package)).unwrap();
            let job=Job{scope:corpus.scope().clone(),request:"test".into(),source:Source::Text(cfg.clone())};
            (corpus,cfg,job)
        };
        let first=wait(&driver,"1");
        wait_index(&driver,1);
        let (a,ca,qa)=partition(first.branches[0].release.as_ref().unwrap());
        let old=Text::open(&text,&a,&ca).unwrap();
        let live=||check().is_ok();
        assert_eq!(old.search_checked(&qa,"first",live).unwrap().1.len(),1);
        let next=repo.run("user",&["rev-parse","main"]);
        repo.run("remote.git",&["update-ref","refs/heads/main",&next]);
        driver.change(first.revision.parse().unwrap(),Action::Sync).unwrap();
        let second=wait(&driver,"2");
        wait_index(&driver,2);
        let (b,cb,qb)=partition(second.branches[0].release.as_ref().unwrap());
        let current=Text::open(&text,&b,&cb).unwrap();
        assert_eq!(current.search_checked(&qb,"second-version",live).unwrap().1.len(),1);
        assert!(current.search_checked(&qb,"first",live).unwrap().1.is_empty());
        assert!(current.search_checked(&qa,"first",live).is_err());
        assert_eq!(old.search_checked(&qa,"first",live).unwrap().1.len(),1);
        approved.store(false,Ordering::Release);
        assert!(old.search_checked(&qa,"first",live).is_err());
        assert!(current.search_checked(&qb,"second-version",live).is_err());
        assert_eq!(driver.status(),Err(Error::Forbidden));
        driver.revoke().unwrap();
    }

    #[test]
    fn bare_remote_to_native_history_with_live_reader_and_restart(){
        let repo=Repo::new();
        let root=repo.root.path();
        let mut host=manager(root);
        host.change_at(host.state().revision,Action::Track(binding("main")),100).unwrap();
        let store=catalog(root);
        let reader=store.connect("read".into()).unwrap();
        let approved=Arc::new(AtomicBool::new(true));
        let flag=Arc::clone(&approved);
        let check:Authorization=Arc::new(move||{
            if flag.load(Ordering::Acquire){Ok(())}else{Err(Error::Forbidden)}
        });
        let mut driver=start(host,repo.mirror(),builder(),targets(&store),check.clone()).unwrap();
        assert!(driver.bound_to(&check));
        let first=wait(&driver,"1");
        let first_id=first.branches[0].release.clone().unwrap();
        let expires=Instant::now()+Duration::from_secs(300);
        let old=store.pin(&reader,&first_id,RULES,expires).unwrap();
        let original=store.read(&reader,&old).unwrap();
        let sizes:Vec<_>=original.rows.iter().filter(|(name,_)|name=="byteSize").collect();
        assert_eq!(sizes.len(),1);
        assert_eq!(sizes[0].1[1].to_string(),"5");
        let blob=triai_core::package::ObjectId::Number(sizes[0].1[0].clone());
        assert_eq!(original.objects.iter().find(|(id,_)|*id==blob).unwrap().1,b"first");
        assert_eq!(driver.change(first.revision.parse().unwrap(),Action::Rebind(binding("unapproved"))),Err(Error::Forbidden));
        let second_commit=repo.run("user",&["rev-parse","main"]);
        repo.run("remote.git",&["update-ref","refs/heads/main",&second_commit]);
        driver.change(first.revision.parse().unwrap(),Action::Sync).unwrap();
        let second=wait(&driver,"2");
        assert_eq!(second.branches[0].published_commit.as_ref(),Some(&second_commit));
        let second_id=second.branches[0].release.clone().unwrap();
        assert_ne!(first_id,second_id);
        assert_eq!(store.current(&reader).unwrap().as_ref(),Some(&second_id));
        let new=store.pin(&reader,&second_id,RULES,expires).unwrap();
        let latest=store.read(&reader,&new).unwrap();
        assert_eq!(latest.parent.as_ref(),Some(&first_id));
        let updated=latest.rows.iter().find(|(name,_)|name=="byteSize").unwrap();
        let new_blob=triai_core::package::ObjectId::Number(updated.1[0].clone());
        assert_eq!(latest.objects.iter().find(|(id,_)|*id==new_blob).unwrap().1,b"second-version");
        assert_eq!(store.read(&reader,&old).unwrap(),original);
        assert_eq!(fs::read(repo.path("user/one")).unwrap(),b"unsaved");
        driver.shutdown().unwrap();
        drop((old,new,reader,store));

        let store=catalog(root);
        let mut driver=start(manager(root),repo.mirror(),builder(),targets(&store),check).unwrap();
        let revision=driver.status().unwrap().revision.parse().unwrap();
        driver.change(revision,Action::Sync).unwrap();
        let same=wait(&driver,"3");
        assert_eq!(same.branches[0].release.as_ref(),Some(&second_id));
        approved.store(false,Ordering::Release);
        assert_eq!(driver.status(),Err(Error::Forbidden));
        driver.revoke().unwrap();
        let reader=store.connect("new-reader".into()).unwrap();
        assert_eq!(store.current(&reader).unwrap(),Some(second_id));
    }

    #[cfg(target_os="linux")]
    #[test]
    fn headless_registry_supervises_the_real_publisher(){
        use std::{io::Write,os::unix::fs::OpenOptionsExt};
        let repo=Repo::new();
        let root=repo.root.path().canonicalize().unwrap();
        let registry=root.join("registry.json");
        let mut settings=manager(&root);
        settings.change_at(settings.state().revision,Action::Track(binding("main")),100).unwrap();
        let policy=serde_json::json!({
            "schema":"triai-repository-sync/1","workspace":"ws","repository":"repo",
            "interval_seconds":3600,"allow_sync":true,
            "recipes":[{"profile":"standard","dependencies":"base",
                "inputs":settings.state().branches["trunk"].inputs}]
        });
        drop(settings);
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&registry).unwrap()
            .write_all(&serde_json::to_vec(&policy).unwrap()).unwrap();
        let store=catalog(&root);
        let reader=store.connect("observer".into()).unwrap();
        let host=supervise(&root,&registry,repo.mirror(),builder(),targets(&store)).unwrap();
        let end=Instant::now()+Duration::from_secs(60);
        let release=loop{
            if let Some(release)=store.current(&reader).unwrap(){break release}
            assert!(Instant::now()<end&&host.running());
            thread::sleep(Duration::from_millis(10));
        };
        assert!(host.running());
        fs::remove_file(&registry).unwrap();
        assert_eq!(host.refresh(),Err(Error::Forbidden));
        assert!(!host.running());
        assert_eq!(store.current(&reader).unwrap(),Some(release));
    }
}
