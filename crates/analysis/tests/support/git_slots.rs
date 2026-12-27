use std::{collections::BTreeMap,fs,path::PathBuf,process::Command};
use triai_analysis::{git::repository::Registry,workspace::{bindings::{self,Binding},capture::Capture}};
use triai_core::workspace::{Inputs,Mount,Selection};

pub(super) struct Repo(pub(super) PathBuf);
impl Drop for Repo {
    fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}
}
impl Repo {
    fn git(&self,args:&[&str])->String{
        let output=Command::new("git").current_dir(&self.0)
            .args(["-c","user.name=Fixture","-c","user.email=fixture@example.invalid","-c","commit.gpgSign=false"])
            .env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("GIT_INDEX_FILE")
            .env("GIT_CONFIG_NOSYSTEM","1").env("GIT_CONFIG_GLOBAL",self.0.join("no-config"))
            .args(args).output().unwrap();
        assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
    pub(super) fn new(name:&str)->Self{
        let path=std::env::temp_dir().join(format!("triai-release-{name}-{}",std::process::id()));
        fs::create_dir(&path).unwrap();
        let repo=Self(path);
        repo.git(&["init","-q","-b","main"]);
        repo
    }
    pub(super) fn commit(&self,text:&str)->String{
        fs::write(self.0.join("api"),text).unwrap();
        self.git(&["add","api"]);
        self.git(&["commit","-qm",text]);
        self.git(&["rev-parse","HEAD"])
    }
}

pub(super) fn scan(registry:&Registry,stable:&str)->Capture{
    let inputs=Inputs{workspace:"w".into(),
        root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
        dependencies:BTreeMap::new(),configuration:b"debug".to_vec(),
        producer:"git/1".into(),coverage:b"api".to_vec()};
    let mounts=[("compat",Selection::Commit(stable.into())),("live",Selection::Branch("main".into()))]
        .map(|(slot,selection)|Binding{workspace:"w".into(),from:None,slot:slot.into(),
            target:Mount{repository:"lib".into(),selection}});
    let locked=bindings::resolve(registry,inputs,mounts).unwrap();
    Capture::from_snapshot(registry,locked.snapshot).unwrap()
}
