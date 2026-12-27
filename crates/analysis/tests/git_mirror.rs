use std::{
    env,fs,path::{Path,PathBuf},process::Command,
    sync::atomic::{AtomicBool,AtomicU64,Ordering},
};
use triai_analysis::workspace::{mirror::GitMirror,sync::{Failure,Mirror}};
use triai_core::workspace::{Mount,Selection};

struct Fixture{
    dir:PathBuf,
    git:PathBuf,
    work:PathBuf,
    bare:PathBuf,
    cache:PathBuf,
}

impl Drop for Fixture{
    fn drop(&mut self){let _=fs::remove_dir_all(&self.dir);}
}

impl Fixture{
    fn git(&self,root:&Path,args:&[&str])->String{
        let out=Command::new(&self.git).current_dir(root)
            .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_OBJECT_DIRECTORY").env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .env("GIT_CONFIG_NOSYSTEM","1").env("GIT_CONFIG_GLOBAL",self.dir.join("absent"))
            .args(["-c","user.name=Fixture","-c","user.email=fixture@example.invalid",
                   "-c","commit.gpgsign=false","-c","core.autocrlf=false"])
            .args(args).output().unwrap();
        assert!(out.status.success(),"fixture failed at {}",args[0]);
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    fn new()->Self{
        static SEQ:AtomicU64=AtomicU64::new(0);
        let git=env::split_paths(&env::var_os("PATH").unwrap())
            .map(|dir|dir.join(if cfg!(windows){"git.exe"}else{"git"}))
            .find(|path|path.is_absolute()&&path.is_file()).unwrap();
        let dir=env::temp_dir().join(format!("tri-mirror-{}-{}",std::process::id(),SEQ.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        let f=Self{work:dir.join("user"),bare:dir.join("source.git"),cache:dir.join("mirror.git"),git,dir};
        f.git(&f.dir,&["init","-q","--template=","-b","main","user"]);
        fs::write(f.work.join("one"),"base").unwrap();
        f.git(&f.work,&["add","one"]);
        f.git(&f.work,&["commit","-qm","first"]);
        f.git(&f.work,&["branch","feature/x"]);
        f.git(&f.dir,&["clone","--bare","--no-hardlinks","--quiet","user","source.git"]);
        fs::write(f.work.join("one"),"staged").unwrap();
        f.git(&f.work,&["add","one"]);
        fs::write(f.work.join("one"),"draft").unwrap();
        fs::write(f.work.join("untracked"),"keep").unwrap();
        f
    }
    fn state(&self)->Vec<Vec<u8>>{
        ["one","untracked",".git/index",".git/HEAD",".git/config",".git/refs/heads/main"]
            .iter().map(|path|fs::read(self.work.join(path)).unwrap()).collect()
    }
    fn mount(selection:Selection)->Mount{Mount{repository:"origin".into(),selection}}
}

#[test]
fn isolated_fetch_fast_forward_force_rename_delete_and_pinned_history(){
    let f=Fixture::new();
    let before=f.state();
    let mut mirror=GitMirror::new(&f.git).unwrap();
    mirror.grant_file("origin",&f.bare,&f.cache).unwrap();
    let stop=AtomicBool::new(false);
    let refresh=|m:&mut GitMirror|m.refresh("origin",&stop).unwrap();
    let branch=|b:&str|Fixture::mount(Selection::Branch(b.into()));
    refresh(&mut mirror);
    let old=mirror.resolve(&branch("main")).unwrap();
    assert_eq!(mirror.resolve(&branch("feature/x")).unwrap(),old);
    assert_eq!(mirror.branches("origin").unwrap().len(),2);
    let next=f.git(&f.bare,&["commit-tree",&old.tree,"-p",&old.commit,"-m","second"]);
    f.git(&f.bare,&["update-ref","refs/heads/main",&next]);
    assert_eq!(mirror.resolve(&branch("main")).unwrap(),old);
    refresh(&mut mirror);
    assert_eq!(mirror.resolve(&branch("main")).unwrap().commit,next);
    assert!(mirror.is_ancestor("origin",&old.commit,&next).unwrap());
    assert!(!mirror.is_ancestor("origin",&next,&old.commit).unwrap());
    let other=f.git(&f.bare,&["commit-tree",&old.tree,"-m","unrelated"]);
    f.git(&f.bare,&["update-ref","refs/heads/main",&other]);
    f.git(&f.bare,&["update-ref","refs/heads/renamed",&old.commit]);
    f.git(&f.bare,&["update-ref","-d","refs/heads/feature/x"]);
    refresh(&mut mirror);
    assert!(!mirror.is_ancestor("origin",&next,&other).unwrap());
    assert_eq!(mirror.resolve(&branch("main")).unwrap().commit,other);
    assert_eq!(mirror.resolve(&branch("feature/x")),Err(Failure::Missing));
    assert_eq!(mirror.resolve(&branch("renamed")).unwrap(),old);
    let fixed=Fixture::mount(Selection::Commit(next.clone()));
    assert_eq!(mirror.resolve(&fixed).unwrap().commit,next);
    f.git(&f.bare,&["update-ref","-d","refs/heads/main"]);
    refresh(&mut mirror);
    assert_eq!(mirror.resolve(&branch("main")),Err(Failure::Missing));
    assert_eq!(mirror.resolve(&fixed).unwrap().commit,next);
    drop(mirror);
    let mut restarted=GitMirror::new(&f.git).unwrap();
    restarted.grant_file("origin",&f.bare,&f.cache).unwrap();
    refresh(&mut restarted);
    assert_eq!(restarted.resolve(&fixed).unwrap().commit,next);
    assert_eq!(before,f.state());
    assert!(!f.cache.join("one").exists());
    assert!(!f.cache.join("index").exists());
}

#[test]
fn grants_are_exact_cancellable_and_never_write_to_a_user_tree(){
    let f=Fixture::new();
    let before=f.state();
    let mut m=GitMirror::new(&f.git).unwrap();
    let cancel=AtomicBool::new(false);
    assert_eq!(m.refresh("origin",&cancel),Err(Failure::Unauthorized));
    assert_eq!(m.grant_file("origin",&f.bare,&f.work.join("temp")),Err(Failure::Unauthorized));
    assert!(!f.work.join("temp").exists());
    assert_eq!(m.grant_file("origin",&f.work,&f.cache),Err(Failure::Unauthorized));
    assert_eq!(m.grant_file("origin",&f.bare,&f.work),Err(Failure::Unauthorized));
    for url in ["https://secret@host/repo","https://host/repo?token=s","ext::program","file:///tmp/x","http://host/repo"]{
        assert_eq!(m.grant_https("origin",url,&f.cache,None),Err(Failure::Invalid));
    }
    assert!(!f.cache.exists());
    m.grant_local("local",&f.work).unwrap();
    m.refresh("local",&cancel).unwrap();
    assert!(m.branches("local").unwrap().contains_key("main"));
    m.grant_file("origin",&f.bare,&f.cache).unwrap();
    cancel.store(true,Ordering::Release);
    assert_eq!(m.refresh("origin",&cancel),Err(Failure::Cancelled));
    cancel.store(false,Ordering::Release);
    m.refresh("origin",&cancel).unwrap();
    let branch=Fixture::mount(Selection::Branch("main".into()));
    let pinned=m.resolve(&branch).unwrap();
    fs::rename(&f.bare,f.dir.join("offline")).unwrap();
    assert_eq!(m.refresh("origin",&cancel),Err(Failure::Offline));
    assert_eq!(m.resolve(&branch),Err(Failure::Missing));
    assert_eq!(m.registry().resolve(&Fixture::mount(Selection::Commit(pinned.commit.clone()))).unwrap(),pinned);
    fs::rename(f.dir.join("offline"),&f.bare).unwrap();
    fs::write(f.cache.join("config"),"[include]\n path = /private\n").unwrap();
    assert_eq!(m.refresh("origin",&cancel),Err(Failure::Unauthorized));
    m.revoke("origin");
    assert_eq!(m.resolve(&branch),Err(Failure::Unauthorized));
    assert_eq!(f.state(),before);
}

#[test]
fn scheduler_rechecks_live_refs_and_preserves_old_head_after_failure(){
    use triai_analysis::workspace::sync::{Mode,Scheduler};
    use triai_core::workspace::Inputs;
    let f=Fixture::new();
    let before=f.state();
    let mut mirror=GitMirror::new(&f.git).unwrap();
    mirror.grant_file("origin",&f.bare,&f.cache).unwrap();
    let mut scheduler=Scheduler::new("origin".into(),10,0).unwrap();
    let inputs=|selection|Inputs{
        workspace:"project".into(),root:Fixture::mount(selection),
        configuration:b"configuration".to_vec(),coverage:b"tracked".to_vec(),
        producer:"git/1".into(),dependencies:Default::default(),
    };
    let old=f.git(&f.bare,&["rev-parse","main"]);
    let tree=f.git(&f.bare,&["rev-parse","main^{tree}"]);
    for (name,selection) in [("trunk",Selection::Branch("main".into())),
        ("other",Selection::Branch("feature/x".into())),("pin",Selection::Commit(old.clone()))]{
        scheduler.track(name.into(),inputs(selection),0).unwrap();
    }
    let job=scheduler.begin(0).unwrap().unwrap().prepare(&mut mirror);
    assert_eq!(job.plans().count(),3);
    scheduler.finish(0,job,&mirror,|p|Ok(format!("base-{}",p.id))).unwrap();
    let mut scheduler=Scheduler::restore(&scheduler.save().unwrap()).unwrap();
    let base=scheduler.head(None).unwrap();
    let unchanged=scheduler.begin(10).unwrap().unwrap().prepare(&mut mirror);
    assert_eq!(unchanged.plans().count(),0);
    scheduler.finish(10,unchanged,&mirror,|_|panic!("unchanged")).unwrap();
    let next=f.git(&f.bare,&["commit-tree",&tree,"-p",&old,"-m","advance"]);
    f.git(&f.bare,&["update-ref","refs/heads/main",&next]);
    let advance=scheduler.begin(20).unwrap().unwrap().prepare(&mut mirror);
    assert_eq!(advance.plans().map(|p|p.mode).collect::<Vec<_>>(),[Mode::FastForward]);
    let replacement=f.git(&f.bare,&["commit-tree",&tree,"-m","replacement"]);
    f.git(&f.bare,&["update-ref","refs/heads/main",&replacement]);
    mirror.refresh("origin",&AtomicBool::new(false)).unwrap();
    scheduler.finish(20,advance,&mirror,|_|panic!("stale")).unwrap();
    assert_eq!(scheduler.head(None),Some(base.clone()));
    let changed=scheduler.begin(20).unwrap().unwrap().prepare(&mut mirror);
    assert_eq!(changed.plans().map(|p|p.mode).collect::<Vec<_>>(),[Mode::RecheckBaseline]);
    scheduler.finish(20,changed,&mirror,|_|Err(Failure::Build)).unwrap();
    assert_eq!(scheduler.head(None),Some(base));
    let retry=scheduler.begin(scheduler.state().next_sync).unwrap().unwrap().prepare(&mut mirror);
    scheduler.finish(40,retry,&mirror,|_|Ok("updated".into())).unwrap();
    assert_eq!(scheduler.head(None).unwrap().commit,replacement);
    for id in ["pin","other"]{assert_eq!(scheduler.head(Some(id)).unwrap().commit,old);}
    assert_eq!(f.state(),before);
}

#[cfg(unix)]
#[test]
fn cancellation_interrupts_a_running_transport_without_publishing_stale_refs(){
    use std::{os::unix::fs::PermissionsExt,sync::Arc,time::{Duration,Instant}};
    let f=Fixture::new();
    let before=f.state();
    let mut original=GitMirror::new(&f.git).unwrap();
    original.grant_file("origin",&f.bare,&f.cache).unwrap();
    original.refresh("origin",&AtomicBool::new(false)).unwrap();
    drop(original);
    // The fixture acts only as the transport executable. Never contact a
    // network, inherit a user configuration or print credentials.
    let program=f.dir.join("slow-git");
    fs::write(&program,b"#!/bin/sh\n[ \"$GIT_ALLOW_PROTOCOL\" = file ] || exit 2\n[ \"$GIT_TERMINAL_PROMPT\" = 0 ] || exit 3\n: > started\nexec sleep 15\n").unwrap();
    fs::set_permissions(&program,fs::Permissions::from_mode(0o700)).unwrap();
    let mut mirror=GitMirror::new(&program).unwrap();
    mirror.grant_file("origin",&f.bare,&f.cache).unwrap();
    let cancelled=Arc::new(AtomicBool::new(false));
    let flag=cancelled.clone();
    let started=f.cache.join("started");
    let signal=std::thread::spawn(move||{
        let start=Instant::now();
        while !started.exists()&&start.elapsed()<Duration::from_secs(5){
            std::thread::sleep(Duration::from_millis(10));
        }
        flag.store(true,Ordering::Release);
        started.exists()
    });
    let result=mirror.refresh("origin",&cancelled);
    assert!(signal.join().unwrap());
    assert_eq!(result,Err(Failure::Cancelled));
    assert_eq!(mirror.branches("origin"),Err(Failure::Missing));
    assert_eq!(f.state(),before);
}
