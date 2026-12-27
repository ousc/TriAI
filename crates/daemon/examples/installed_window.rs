//! Linux integration fixture, never a general installer.
//! Args: STORE READER DESKTOP DESKTOP_SHA256 LOCAL_GIT_DIRECTORY [--source].
//! Or: STORE READER DESKTOP DESKTOP_SHA256 --first-run MANIFEST_SHA256 [--directory] [--source] [--coverage].
//! First-run uses the detached import fixture, search-text and no Git grants.
//! The digest must come from the trusted export, independently of STORE.
//! Directory access pins app's archived commit and grants no source access.
//! In Git mode --source requires seed_calls(root, replay=False).
//! Seed a fresh private STORE via tools/ci/service_pair.py, add an exclusive
//! .installed-window-test (0600, "triAI-test\n"), and commit atlas.cj on main.
//! The test Git directory lives under STORE or next to it in a private parent.
//! The two sync destinations are fresh private catalogs, separate from w/a.
#[cfg(all(feature="native",feature="repository-sync",target_os="linux",target_arch="x86_64"))]
mod fixture{
    use serde_json::{Value,json};
    use sha2::{Digest,Sha256};
    use std::{
        collections::BTreeMap,fs,io::{self,Write},
        os::unix::fs::{DirBuilderExt,MetadataExt,OpenOptionsExt},path::{Path,PathBuf},
        sync::{Arc,atomic::AtomicBool},
    };
    use triai_analysis::workspace::{
        capture::File,mirror::GitMirror,sync::Mirror,sync_build::{Builder,FileSizeVerifier,FileSizes},
    };
    use triai_core::workspace::Inputs;
    use triai_daemon::{
        protocol::Error,repository_sync::{
            Action,Backend,Binding,Selection,fleet::Startup,pipeline::{self,Destination},registry::Registry,
        },service::{launch_with_repositories,RepositoryService},
    };
    use triai_store::{archive::Archive,catalog::commit::Native};

    fn allowed(ok:bool)->Result<(),Error>{ok.then_some(()).ok_or(Error::Forbidden)}
    fn denied<T>(_:T)->Error{Error::Forbidden}

    fn owned(path:&Path)->Result<fs::Metadata,Error>{
        allowed(path.is_absolute()&&path.canonicalize().map_err(denied)?.as_os_str()==path.as_os_str())?;
        let meta=fs::symlink_metadata(path).map_err(denied)?;
        allowed(meta.uid()==rustix::process::geteuid().as_raw()&&meta.mode()&0o022==0)?;
        Ok(meta)
    }
    fn private_dir(path:&Path)->Result<(),Error>{
        let meta=owned(path)?;
        allowed(meta.is_dir()&&meta.mode()&0o7777==0o700)
    }
    fn read(path:&Path)->Result<Vec<u8>,Error>{
        bounded_file(path,16384)
    }
    fn bounded_file(path:&Path,limit:u64)->Result<Vec<u8>,Error>{
        use std::io::Read;
        let meta=owned(path)?;
        allowed(meta.is_file()&&meta.nlink()==1&&meta.mode()&0o7777==0o600&&meta.len()<=limit)?;
        let file=fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK)
            .open(path).map_err(denied)?;
        let opened=file.metadata().map_err(denied)?;
        allowed(opened.dev()==meta.dev()&&opened.ino()==meta.ino())?;
        let mut bytes=Vec::new();
        file.take(limit+1).read_to_end(&mut bytes).map_err(denied)?;
        allowed(bytes.len() as u64==meta.len())?;
        Ok(bytes)
    }
    // The source-capable fixture accepts one literal package. A valid digest
    // supplied next to an arbitrary release is not an authorization to read it.
    fn source_fixture(initial:&Value)->Result<(),Error>{
        let rows=json!([
            ["buildPath",[260,261,262]],["byteSize",[264,4]],
            ["calleeName",[258,258]],["completeScope",[257,258]],
            ["enclosing",[258,256]],["fileIn",[263,261,262,264]],
            ["lexical",[258,265,1]],["lexical",[259,265,0]],["memberOf",[260,261]],
            ["rangeAt",[258,261,0,1]],["rangeAt",[259,261,2,3]],
            ["spelling",[258,266,265]],["spelling",[259,266,265]],
            ["staticMethod",[259]],["targetUnit",[257,260]],["tokenRole",[258,3]],["validTarget",[257]]
        ]);
        let sources=rows.as_array().ok_or(Error::Forbidden)?.iter().map(|row|{
            if row[0]=="calleeName"{json!([row,264,0,1,"fixture/1"])}
            else{json!([row,"manifest",0,8,"fixture/1"])}
        }).collect::<Vec<_>>();
        let dictionary=["a","b-target","c-site","d-callee","e-unit","f-file","g-path",
            "h-tree","i-blob","j-scope","k-name"].iter().enumerate()
            .map(|(i,key)|json!([256+i,"symbol",json!([key]).to_string()])).collect::<Vec<_>>();
        allowed(initial==&json!({
            "schema":"triai/1","release":"a","parent":null,
            "ids":[0,1,2,3,4,256,257,258,259,260,261,262,263,264,265,266],
            "rows":rows,"dictionary":dictionary,
            "objects":[["manifest","bWFuaWZlc3Q="],[264,"ZiBmCg=="]],
            "sources":sources,"approvals":[]
        }))
    }
    fn check(root:&Path,source:&Path,with_source:bool)->Result<(),Error>{
        private_dir(root)?;
        allowed(root.starts_with("/tmp")&&read(&root.join(".installed-window-test"))?==b"triAI-test\n")?;
        let parent=source.parent().ok_or(Error::Forbidden)?;
        if parent!=root{
            allowed(root.parent()==Some(parent)&&source!=root)?;
            private_dir(parent)?;
        }
        allowed(owned(source)?.is_dir())?;
        // Neither reopen a live installation nor allow the seed's native
        // paths to refer to pre-existing files, including dangling symlinks.
        for name in ["workspace","objects","catalog.lbug",".triai-ipc","window-sync"]{
            allowed(fs::symlink_metadata(root.join(name)).is_err_and(|e|e.kind()==io::ErrorKind::NotFound))?;
        }
        for item in fs::read_dir(root).map_err(denied)?{
            let name=item.map_err(denied)?.file_name();
            let name=name.to_string_lossy();
            allowed(!name.starts_with("sync-")&&!name.starts_with("catalog.lbug"))?;
        }
        let bytes=read(&root.join("initial.json"))?;
        let initial:Value=serde_json::from_slice(&bytes).map_err(denied)?;
        let policy:Value=serde_json::from_slice(&read(&root.join("policy.json"))?).map_err(denied)?;
        let digest=format!("{:x}",Sha256::digest(&bytes));
        allowed(initial["schema"]=="triai/1"&&initial["release"]=="a"&&initial["parent"].is_null()
            &&policy==json!({"workspace":"w","replay":!with_source,"approved":{"a":digest}}))?;
        if with_source{source_fixture(&initial)?;}
        let git=if source.join(".git").is_dir(){source.join(".git")}else{source.to_owned()};
        allowed(owned(&git)?.is_dir())?;
        let config=git.join("config");
        let metadata=owned(&config)?;
        allowed(metadata.is_file()&&metadata.len()<=16384)?;
        for line in fs::read_to_string(config).map_err(denied)?.lines(){
            let line=line.trim();
            if line.starts_with('['){allowed(line.eq_ignore_ascii_case("[core]")||line.eq_ignore_ascii_case("[user]"))?;}
        }
        Ok(())
    }

    fn fresh_store<V:triai_core::package::EvidenceVerifier+Send+Sync>(
        root:&Path,verifier:V,
    )->Result<Native<V>,Error>{
        let objects=root.join("objects");
        fs::DirBuilder::new().mode(0o700).create(&objects).map_err(denied)?;
        let db=lbug::Database::new(root.join("catalog.lbug"),lbug::SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
            .throw_on_wal_replay_failure(true)).map_err(|_|Error::Internal)?;
        let archive=Archive::open(objects).map_err(|_|Error::Internal)?;
        Native::open(db,archive,verifier).map_err(|_|Error::Internal)
    }

    fn destination(root:&Path)->Result<Destination<FileSizeVerifier>,Error>{
        fs::DirBuilder::new().mode(0o700).create(root).map_err(denied)?;
        let store=Arc::new(fresh_store(root,FileSizeVerifier)?);
        let grant=store.connect("fixture-publisher".into()).map_err(denied)?;
        Ok(Destination{store,grant})
    }

    fn serve(mut host:RepositoryService,repo:&str,desktop:&Path,source:Option<(&str,[String;3])>)->Result<(),Error>{
        if let Some((release,call))=source{
            host.open_desktop_with_source(repo,desktop,release,[call].into())?;
        }else{
            host.open_desktop(repo,desktop)?;
        }
        wait_for_shutdown(host,repo,None)
    }

    fn wait_for_shutdown(host:RepositoryService,repo:&str,coverage:Option<&Path>)->Result<(),Error>{
        let pid=host.desktop_pid(repo)?;
        {
            let mut out=io::stdout().lock();
            writeln!(out,"DESKTOP_PID={pid}").and_then(|()|out.flush()).map_err(|_|Error::Internal)?;
        }
        io::copy(&mut io::stdin().lock(),&mut io::sink()).map_err(|_|Error::Internal)?;
        let report=coverage.map(|root|{
            allowed(host.desktop_pid(repo)?==pid)?;
            Ok::<_,Error>((root,host.desktop_read_coverage(repo)?))
        }).transpose()?;
        host.shutdown()?;
        if let Some((root,report))=report{
            let mut out=fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
                .open(root.join(".managed-coverage")).map_err(denied)?;
            writeln!(out,"{report}").map_err(denied)?;
        }
        Ok(())
    }

    fn executables(reader:&Path,desktop:&Path,digest:&str)->Result<(),Error>{
        allowed(reader.is_absolute()&&reader.is_file()&&!reader.is_symlink()
            &&desktop.is_absolute()&&desktop.is_file()&&!desktop.is_symlink())?;
        let mut hash=Sha256::new();
        io::copy(&mut fs::File::open(desktop).map_err(denied)?,&mut hash).map_err(denied)?;
        allowed(format!("{:x}",hash.finalize())==digest)
    }

    #[cfg(feature="search-text")]
    fn first_run(args:&[PathBuf],with_directory:bool,with_source:bool,coverage:bool)->Result<(),Error>{
        use triai_analysis::workspace::sync::Failure;
        use triai_core::{
            package::{Nat,Package},plan::Plan,query::BoundQuery,
            workspace::{Snapshot,snapshot::Publication},
        };
        use triai_daemon::repository_sync::driver::Driver;
        let [root,reader,desktop,image,_,expected]=args else{return Err(Error::BadQuery)};
        let image=image.to_str().ok_or(Error::BadQuery)?;
        executables(reader,desktop,image)?;
        private_dir(root)?;
        allowed(root.starts_with("/tmp") && read(&root.join(".installed-window-test"))?==b"triAI-test\n")?;
        for item in fs::read_dir(root).map_err(denied)?{
            let item=item.map_err(denied)?;
            allowed(matches!(item.file_name().to_str(),Some(".installed-window-test"|"initial.json"|"manifest.json"|"policy.json")))?;
        }
        let sha=|bytes:&[u8]|format!("{:x}",Sha256::digest(bytes));
        let raw=read(&root.join("manifest.json"))?;
        allowed(expected.to_str()==Some(sha(&raw).as_str()))?;
        let manifest:Value=serde_json::from_slice(&raw).map_err(denied)?;
        let bytes=bounded_file(&root.join("initial.json"),256*1024)?;
        let policy=read(&root.join("policy.json"))?;
        let package=Package::parse(&bytes).map_err(denied)?;
        let package_digest=sha(&bytes);
        allowed(package.release=="first" && package.objects.len()==3 && package.approvals.is_empty()
            && serde_json::to_vec(&package).map_err(denied)?==bytes)?;

        // The only possible original disclosure is the identifier in this
        // fixed ArkTS invocation. No caller-selected object, path or range.
        const APP:&[u8]=b"import { lookup } from './api'\n\nexport function resolve(id: number): number {\n  return lookup(id);\n}\n";
        const LIB:&[u8]=b"export function lookup(id: number): number {\n  return id;\n}\n";
        let object=|body:&[u8]|package.objects.iter().find(|(_,b)|b.as_slice()==body)
            .map(|(id,_)|id).ok_or(Error::Forbidden);
        let app=object(APP)?;
        let lib=object(LIB)?;
        let (_,record)=package.objects.iter().find(|(id,_)|id!=app&&id!=lib).ok_or(Error::Forbidden)?;
        let archived:Value=serde_json::from_slice(record).map_err(denied)?;
        let publication:Publication=serde_json::from_value(archived["publication"].clone()).map_err(denied)?;
        let snapshot=Snapshot::restore(record,&publication).map_err(denied)?;
        let inputs=snapshot.inputs();
        let dep=snapshot.dependency("api").ok_or(Error::Forbidden)?;
        let binding=inputs.dependencies.get("api").ok_or(Error::Forbidden)?;
        allowed(publication.release=="first" && inputs.workspace=="w" && inputs.root.repository=="app"
            && inputs.dependencies.len()==1 && binding.repository=="lib"
            && binding.selection==triai_core::workspace::Selection::Commit(dep.commit.clone()))?;
        let id=|key:&str|package.ids.iter().find(|v|manifest[key]==v.to_string()).cloned().ok_or(Error::Forbidden);
        let caller=id("caller")?;
        let args=[id("target")?,id("site")?,id("callee")?];
        let [target,site,callee]=&args;
        let offset=|bytes:&[u8],pattern:&[u8]|bytes.windows(pattern.len())
            .position(|s|s==pattern).ok_or(Error::Forbidden);
        let owner=offset(APP,b"resolve(id:")?;
        let call=offset(APP,b"lookup(id)")?;
        let declaration=offset(LIB,b"lookup(id:")?;
        let at=|table:&str,entity:&Nat,body:&[u8],start:usize,len:usize|->Result<(),Error>{
            let mut sources=package.sources.iter().filter(|s|s.0.0==table && s.0.1.first()==Some(entity));
            let (_,blob,lo,hi,_)=sources.next().ok_or(Error::Forbidden)?;
            allowed(sources.next().is_none() && blob==object(body)? &&
                *lo==Nat::from(start as u64) && *hi==Nat::from((start+len) as u64))
        };
        at("rangeAt",&caller,APP,owner,7)?;
        at("rangeAt",site,APP,call,10)?;
        at("calleeName",site,APP,call,6)?;
        at("rangeAt",callee,LIB,declaration,6)?;
        let plan=Plan::embedded().map_err(denied)?;
        let query=BoundQuery::new("first",Some(&package),&plan,2_000_000).map_err(denied)?;
        allowed(query.ask(&format!(r#"["atom","R14",{target},{caller},{site}]"#)).map_err(denied)?
            && query.ask(&format!(r#"["atom","R18",{target},{site},{callee}]"#)).map_err(denied)?)?;
        let honey=sha(&serde_json::to_vec(&("w","first","R18",&args)).map_err(denied)?);
        allowed(manifest==json!({
            "schema":"triai-first-run/1","workspace":"w","release":"first",
            "repository":"app","dependency":"lib","slot":"api","app_commit":snapshot.root().commit,
            "lib_commit":dep.commit,"app_sha256":sha(APP),"lib_sha256":sha(LIB),
            "package_sha256":package_digest,"policy_sha256":sha(&policy),"caller":caller.to_string(),
            "target":target.to_string(),"site":site.to_string(),"callee":callee.to_string(),
            "honey_id":honey,"offset":call.to_string(),"length":"6"
        }))?;
        let selection:Value=serde_json::from_slice(&policy).map_err(denied)?;
        allowed(selection==json!({"workspace":"w","replay":false,"approved":{"first":package_digest},
            "text_search":[{"release":"first","build":"debug","spans":[
                {"entity":caller,"kind":"symbol","object":app,"lo":owner,"hi":owner+7},
                {"entity":site,"kind":"symbol","object":app,"lo":call,"hi":call+6}
            ]}]}))?;

        // The fleet requires an authorized driver for desktop launch. Supply
        // no Git grants or publication capabilities for this detached run.
        let private=root.join("window-sync");
        fs::DirBuilder::new().mode(0o700).create(&private).map_err(denied)?;
        let path=private.join("registry.json");
        let config=json!({
            "schema":"triai-repository-sync/1","workspace":"w","repository":"app",
            "allow_sync":true,"interval_seconds":60,"desktop_sha256":image,
            "recipes":[{"profile":"debug","dependencies":"api","inputs":inputs}]
        });
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(denied)?
            .write_all(&serde_json::to_vec(&config).map_err(denied)?).map_err(denied)?;
        let registry=Registry::load(&path)?;
        let mirror=GitMirror::new(Path::new("/usr/bin/git")).map_err(denied)?;
        let startup=Startup::new(registry,path,move|manager,authorize|{
            authorize()?;
            allowed(manager.state().branches.is_empty())?;
            Driver::start_authorized::<()>(manager,mirror,|_,_,_|Err(Failure::Unauthorized),
                |_,_|Err(Failure::Unauthorized),authorize)
        });
        if with_directory{
            // A detached target is keyed by its workspace fingerprint.
            // The generic initial.json bootstrap instead uses the package
            // digest. Install through the native transaction and reopen it.
            use triai_core::session::Target;
            use triai_daemon::service::Policy;
            use triai_store::catalog::Catalog;
            let verifier=Policy::read(root,"w")?;
            allowed(read(&root.join("policy.json"))?==policy)?;
            let mut store=fresh_store(root,verifier)?;
            let writer=store.connect("first-run-directory".into()).map_err(denied)?;
            let target=Target{
                generation:publication.target.generation,
                fingerprint:publication.target.fingerprint.clone(),
            };
            store.observe(target.clone()).map_err(denied)?;
            let release=store.init(&writer,&bytes,target,"triai/1").map_err(denied)?;
            store.revoke(&writer).map_err(denied)?;
            allowed(release==publication.release)?;
        }
        let mut host=launch_with_repositories(root,"w",reader,vec![startup])?;
        allowed(read(&root.join("policy.json"))?==policy &&
            read(&root.join("manifest.json"))?==raw &&
            bounded_file(&root.join("initial.json"),256*1024)?==bytes)?;
        let source=with_source.then(||args.map(|id|id.to_string()));
        if with_directory{
            // The signed-off package fixes both the publication and commit.
            // Neither the WebView nor a checkout chooses the directory root.
            host.open_desktop_with_directory("app",desktop,"first",publication,
                &snapshot.root().commit,source.map(|call|[call].into()))?;
        }else if let Some(call)=source{
            host.open_desktop_with_source("app",desktop,"first",[call].into())?;
        }else{
            host.open_desktop("app",desktop)?;
        }
        wait_for_shutdown(host,"app",coverage.then_some(root.as_path()))
    }

    pub fn run()->Result<(),Error>{
        let mut args=std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>();
        #[cfg(feature="search-text")]
        let coverage=args.get(4).is_some_and(|arg|arg.as_os_str()=="--first-run")
            && args.last().is_some_and(|arg|arg.as_os_str()=="--coverage");
        #[cfg(feature="search-text")]
        if coverage{args.pop();}
        let with_source=args.last().is_some_and(|arg|arg.as_os_str()=="--source");
        if with_source{args.pop();}
        if args.get(4).is_some_and(|arg|arg.as_os_str()=="--first-run"){
            #[cfg(feature="search-text")]
            {
                let with_directory=args.len()==7 && args[6].as_os_str()=="--directory";
                if with_directory{args.pop();}
                return first_run(&args,with_directory,with_source,coverage);
            }
            #[cfg(not(feature="search-text"))]
            return Err(Error::Forbidden);
        }
        let [root,reader,desktop,digest,source]:[PathBuf;5]=args.try_into().map_err(|_|Error::BadQuery)?;
        let digest=digest.to_str().ok_or(Error::BadQuery)?;
        check(&root,&source,with_source)?;
        executables(&reader,&desktop,digest)?;
        // Only grant_local is used. No fetch, ref updates or configured Git helpers.
        let mut mirror=GitMirror::new(Path::new("/usr/bin/git")).map_err(denied)?;
        mirror.grant_local("r",&source).map_err(denied)?;
        mirror.refresh("r",&AtomicBool::new(false)).map_err(denied)?;
        let branch=Selection::Branch("main".into());
        let mount=branch.mount("r")?;
        mirror.resolve(&mount).map_err(denied)?;
        let inputs=Inputs{workspace:"w".into(),root:mount,dependencies:BTreeMap::new(),
            configuration:b"standard".to_vec(),producer:"git".into(),coverage:b"tracked".to_vec()};
        let private=root.join("window-sync");
        fs::DirBuilder::new().mode(0o700).create(&private).map_err(denied)?;
        let path=private.join("registry.json");
        let policy=json!({
            "schema":"triai-repository-sync/1","workspace":"w","repository":"r",
            "allow_sync":true,"interval_seconds":60,"desktop_sha256":digest,
            "recipes":[{"profile":"standard","dependencies":"base","inputs":inputs}]
        });
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(denied)?
            .write_all(&serde_json::to_vec(&policy).map_err(denied)?).map_err(denied)?;
        let registry=Registry::load(&path)?;
        registry.authorize_sync(&path)?;
        let mut targets=BTreeMap::new();
        for name in ["main","dev"]{
            let selection=Selection::Branch(name.into()).mount("r")?;
            targets.insert((name.to_owned(),selection),destination(&private.join(name))?);
        }
        let builder=Builder::new(FileSizes::new(vec![File{slot:None,path:b"atlas.cj".to_vec()}]));
        let startup=Startup::new(registry,path,move|mut manager,authorize|{
            authorize()?;
            let state=manager.state();
            allowed(state.branches.is_empty()&&state.enabled&&!state.paused)?;
            let tracked=manager.change(state.revision,Action::Track(Binding{
                tracking:"main".into(),selection:branch,profile:"standard".into(),dependencies:"base".into(),
            }))?;
            allowed(tracked.enabled&&!tracked.paused&&tracked.default_tracking.as_deref()==Some("main"))?;
            pipeline::start(manager,mirror,builder,targets,authorize)
        });
        let host=launch_with_repositories(&root,"w",&reader,vec![startup])?;
        serve(host,"r",&desktop,with_source.then(||("a",["257","258","259"].map(str::to_owned))))
    }
}

#[cfg(all(feature="native",feature="repository-sync",target_os="linux",target_arch="x86_64"))]
fn main(){
    if let Err(error)=fixture::run(){
        eprintln!("installed window fixture failed: {error:?}");
        std::process::exit(1)
    }
}

#[cfg(not(all(feature="native",feature="repository-sync",target_os="linux",target_arch="x86_64")))]
fn main(){
    eprintln!("requires Linux x86_64, native and repository-sync");
    std::process::exit(1)
}
