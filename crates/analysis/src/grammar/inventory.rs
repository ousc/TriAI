use super::{Error,Tool};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{fs::{self,File},path::{Path,PathBuf}};

const CJ:&str=include_str!("../../grammars/cangjie/source.json");
const ARK:&str=include_str!("../../grammars/arkts/source.json");
const BIN:&str=if cfg!(windows){"probe.exe"}else{"probe"};
const STAGED:&str=if cfg!(windows){"grammar/triai-syntax.exe"}else{"grammar/triai-syntax"};
const NOTICE:&str="grammar/THIRD-PARTY-NOTICES.txt";

fn platform()->Result<&'static str,Error>{
    match (std::env::consts::OS,std::env::consts::ARCH){
        ("linux","x86_64") if cfg!(target_env="gnu")=>Ok("x86_64-unknown-linux-gnu"),
        ("macos","x86_64")=>Ok("x86_64-apple-darwin"),
        ("macos","aarch64")=>Ok("aarch64-apple-darwin"),
        ("windows","x86_64") if cfg!(target_env="msvc")=>Ok("x86_64-pc-windows-msvc"),
        _=>Err(Error::Unsupported)
    }
}

fn regular(root:&Path,name:&str)->Result<PathBuf,Error>{
    if !root.is_absolute() || !root.is_dir() || root.is_symlink(){return Err(Error::Integrity)}
    let mut path=root.canonicalize().map_err(|_|Error::Integrity)?;
    // All names here are compile-time constants. No manifest-supplied
    // executable path, path traversal, or PATH search.
    for component in name.split('/'){
        path.push(component);
        if path.is_symlink(){return Err(Error::Integrity)}
    }
    if !path.is_file() || path.canonicalize().map_err(|_|Error::Integrity)?!=path{return Err(Error::Integrity)}
    Ok(path)
}

fn hash(path:&Path)->Result<String,Error>{
    let mut file=File::open(path).map_err(|_|Error::Integrity)?;
    let mut digest=Sha256::new();
    std::io::copy(&mut file,&mut digest).map_err(|_|Error::Integrity)?;
    Ok(format!("{:x}",digest.finalize()))
}

fn manifest<T:serde::de::DeserializeOwned>(dir:&Path,name:&str,expected:&str)->Result<T,Error>{
    let path=regular(dir,name)?;
    if path.metadata().map_err(|_|Error::Integrity)?.len()>65536{return Err(Error::Inventory)}
    let bytes=fs::read(path).map_err(|_|Error::Integrity)?;
    if format!("{:x}",Sha256::digest(&bytes))!=expected{return Err(Error::Integrity)}
    serde_json::from_slice(&bytes).map_err(|_|Error::Inventory)
}

fn locks()->Result<(Value,Value),Error>{
    Ok((serde_json::from_str(CJ).map_err(|_|Error::Inventory)?,serde_json::from_str(ARK).map_err(|_|Error::Inventory)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle{
    schema:String,target:String,binary:String,size:u64,sha256:String,cargo_lock:String,grammar:Value,runtime:Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset{
    path:String,kind:String,source:String,version:String,sha256:String,license:String,license_sha256:String,redistribute:bool,
}

impl Tool{
    pub(super) fn verify_executable(&self)->Result<(),Error>{
        let exe=&self.executable;
        if exe.is_symlink() || !exe.is_file() || exe.canonicalize().map_err(|_|Error::Integrity)?!=*exe ||
            hash(exe)?!=self.sha256{return Err(Error::Integrity)}
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if exe.metadata().map_err(|_|Error::Integrity)?.permissions().mode() & 0o111 ==0{return Err(Error::Integrity)}
        }
        Ok(())
    }

    /// Load the original build bundle. expected is the manifest SHA-256
    /// from the independently verified native build record, in lowercase hex.
    pub fn bundle(root:&Path,expected:&str)->Result<Self,Error>{
        let b:Bundle=manifest(root,"manifest.json",expected)?;
        let (cj,ark)=locks()?;
        let runtime=serde_json::json!({
            "tree-sitter":{"version":"0.25.10","checksum":"78f873475d258561b06f1c595d93308a7ed124d9977cb26b148c2084a4a3cc87"},
            "tree-sitter-language":{"version":"0.1.7","checksum":"009994f150cc0cd50ff54917d5bc8bffe8cad10ca10d81c34da2ec421ae61782"}
        });
        if b.schema!="triai-grammar/2" || b.target!=platform()? || b.binary!=BIN || b.size==0 ||
            b.grammar!=serde_json::json!({"cangjie":cj,"arkts":ark}) || b.runtime!=runtime{
            return Err(Error::Inventory)
        }
        for (name,source) in [("cangjie.LICENSE",cj),("arkts.LICENSE",ark)]{
            if source["sha256"]["LICENSE"]!=hash(&regular(root,name)?)?{return Err(Error::Integrity)}
        }
        let executable=regular(root,BIN)?;
        if executable.metadata().map_err(|_|Error::Integrity)?.len()!=b.size ||
            hash(&regular(root,"Cargo.lock")?)?!=b.cargo_lock{return Err(Error::Integrity)}
        let tool=Self{executable,sha256:b.sha256};
        tool.verify_executable()?;
        Ok(tool)
    }

    /// Load only the fixed grammar resource in an authenticated desktop stage.
    /// The release manager binds the resources digest to this host platform.
    pub fn staged(root:&Path,expected:&str)->Result<Self,Error>{
        platform()?;
        let entries:Vec<Asset>=manifest(root,"resources.json",expected)?;
        // A private build admits one exact non-distribution manifest. It
        // cannot opt in at runtime, and cannot mix in approved assets.
        let validation=option_env!("TRIAI_VALIDATION_RESOURCES_SHA256");
        if let Some(pin)=validation {
            if pin!=expected || entries.iter().any(|row|row.redistribute)
                || !entries.iter().any(|row|row.path=="components.json"
                    && row.kind=="runtime" && row.source=="triAI local validation only")
            {return Err(Error::Inventory)}
        }
        let mut tools=entries.iter().filter(|a|a.path.eq_ignore_ascii_case(STAGED));
        let entry=tools.next().ok_or(Error::Inventory)?;
        let (cj,ark)=locks()?;
        let source=[&cj,&ark].map(|s|format!("{}#{}",s["repository"].as_str().unwrap_or_default(),s["commit"].as_str().unwrap_or_default())).join(" ");
        let version=format!("cangjie@{} + arkts@{}",cj["version"].as_str().unwrap_or_default(),ark["version"].as_str().unwrap_or_default());
        if tools.next().is_some() || entry.path!=STAGED || entry.kind!="grammar" || entry.redistribute!=validation.is_none() ||
            entry.license!=NOTICE || entry.source!=source || entry.version!=version{return Err(Error::Inventory)}
        let assets=root.join("assets");
        if hash(&regular(&assets,NOTICE)?)?!=entry.license_sha256{return Err(Error::Integrity)}
        let tool=Self{executable:regular(&assets,STAGED)?,sha256:entry.sha256.clone()};
        tool.verify_executable()?;
        Ok(tool)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::git::repository::tests::Fixture;
    use serde_json::json;
    #[test]
    fn staging_requires_both_source_locks_and_rechecks_local_content(){
        if platform().is_err(){return}
        let fixture=Fixture::new();
        let root=fixture.0.canonicalize().unwrap();
        let assets=root.join("assets");
        fs::create_dir_all(assets.join("grammar")).unwrap();
        let exe=assets.join(STAGED);
        // Inert file for integrity validation only. Never executed.
        fs::write(&exe,b"mock asset").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe,fs::Permissions::from_mode(0o755)).unwrap();
        }
        let notice=assets.join(NOTICE);
        fs::write(&notice,b"test composite license").unwrap();
        let entry=json!({
            "path":STAGED,"kind":"grammar",
            "source":"https://github.com/jstzwj/tree-sitter-cangjie.git#5d873a1e3ec88fad82ef84ae8f9e06b0406b5d1f https://github.com/harmony-contrib/tree-sitter-arkts.git#9a97c1e6ac93bc07732c15050a0e560bc63c8d78",
            "version":"cangjie@0.0.2 + arkts@0.3.0","sha256":hash(&exe).unwrap(),
            "license":NOTICE,"license_sha256":hash(&notice).unwrap(),"redistribute":true
        });
        let save=|entries:Value|{
            let path=root.join("resources.json");
            fs::write(&path,serde_json::to_vec(&entries).unwrap()).unwrap();
            hash(&path).unwrap()
        };
        for (key,value) in [("source",json!("quarantined")),("version",json!("unknown")),("path",json!("../tool")),("redistribute",json!(false))]{
            let mut changed=entry.clone();
            changed[key]=value;
            let digest=save(json!([changed]));
            assert_eq!(Tool::staged(&root,&digest).unwrap_err(),Error::Inventory);
        }
        let dup=save(json!([entry,entry]));
        assert_eq!(Tool::staged(&root,&dup).unwrap_err(),Error::Inventory);
        let approved=save(json!([entry]));
        assert_eq!(Tool::staged(&root,&dup).unwrap_err(),Error::Integrity);
        let tool=Tool::staged(&root,&approved).unwrap();
        fs::write(&notice,b"wrong").unwrap();
        assert_eq!(Tool::staged(&root,&approved).unwrap_err(),Error::Integrity);
        fs::write(&exe,b"replacement").unwrap();
        assert_eq!(tool.verify_executable(),Err(Error::Integrity));
    }
}
