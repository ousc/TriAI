//! Offline worker boundary. The trusted installation manifest pins all model
//! files and the authorized launcher. Only a host-bound installed worker in
//! explicit local mode can run without the default kernel restrictions.
//! The host supplies a trusted, immutable installation directory.
mod isolation;
use crate::digest;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub file: PathBuf,
    pub sha256: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub model: String,
    pub license_id: String,
    pub dimensions: usize,
    pub license: Asset,
    pub tokenizer: Asset,
    pub weights: Asset,
    pub runtime: Asset,
    pub launcher: Asset,
}

/// All four values remain literal JSON. This avoids altering large numeric
/// vocabulary identifiers or the ordering of tokenizer configuration entries.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenizerBundle {
    pub tokenizer:Box<RawValue>,
    pub config:Box<RawValue>,
    pub special_tokens_map:Box<RawValue>,
    pub tokenizer_config:Box<RawValue>,
}

impl TokenizerBundle {
    pub fn load(root:&Path,asset:&Asset)->io::Result<Self>{
        let bundle:Self=serde_json::from_slice(&asset.read_verified(root)?)?;
        for field in [&bundle.tokenizer,&bundle.config,&bundle.special_tokens_map,&bundle.tokenizer_config]{
            if !field.get().starts_with('{'){
                return Err(io::ErrorKind::InvalidData.into())
            }
        }
        Ok(bundle)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub manifest: String,
    pub request: String,
    pub vector: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerRequest {
    format:String,
    request:String,
    text:String,
    installation:String,
}

/// Check inherited restrictions before reading a request in the installed
/// launcher. These probes do not connect to a peer or mutate a file.
pub fn verify_worker_isolation()->io::Result<()>{
    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    {
        let status=fs::read_to_string("/proc/self/status")?;
        for (key,want) in [("NoNewPrivs:","1"),("Seccomp:","2")]{
            if !status.lines().any(|line|line.strip_prefix(key).is_some_and(|v|v.trim()==want)){
                return Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        for family in [libc::AF_INET,libc::AF_INET6,libc::AF_UNIX]{
            // SAFETY: socket uses scalar constants. Close any unexpected fd.
            let fd=unsafe{libc::socket(family,libc::SOCK_STREAM,0)};
            if fd>=0{
                // SAFETY: created immediately above and never handed off.
                unsafe{libc::close(fd);}
                return Err(io::ErrorKind::PermissionDenied.into())
            }
            if io::Error::last_os_error().raw_os_error()!=Some(libc::EPERM){
                return Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        if !matches!(fs::OpenOptions::new().write(true).open("/dev/null"),Err(e) if e.raw_os_error()==Some(libc::EPERM)){
            return Err(io::ErrorKind::PermissionDenied.into())
        }
        Ok(())
    }
    #[cfg(not(all(target_os="linux",target_arch="x86_64")))]
    Err(io::ErrorKind::Unsupported.into())
}

/// Run in the isolated worker before creating any model session. Keep the
/// exact installed manifest bytes, including whitespace, across the pipe.
pub fn serve(
    root:&Path, trusted_key:&str, input:impl Read, output:impl Write,
    infer:impl FnOnce(&Installation,&str)->io::Result<Vec<f32>>,
)->io::Result<()>{
    let mut bytes=Vec::new();
    input.take(8_388_609).read_to_end(&mut bytes)?;
    if bytes.len()>8_388_608{return Err(io::ErrorKind::InvalidData.into());}
    let req:WorkerRequest=serde_json::from_slice(&bytes)?;
    if req.format!="triai-embed/1"||req.request!=digest(req.text.as_bytes())
        || req.text.trim().is_empty()||req.text.len()>1_048_576 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let install=preflight(root,req.installation.as_bytes(),trusted_key)?;
    let vector=infer(&install,&req.text)?;
    if vector.len()!=install.dimensions || !vector.iter().all(|value|value.is_finite()){
        return Err(io::ErrorKind::InvalidData.into());
    }
    serde_json::to_writer(output,&Reply{manifest:trusted_key.to_owned(),request:req.request,vector})?;
    Ok(())
}

/// Bind the on-disk installed manifest to this process before reading input.
/// serve() then verifies every asset against the same raw manifest digest.
pub fn verify_installed_worker(root:&Path,pin:&str)->io::Result<()>{
    if !root.ends_with("staged/assets/model"){return Err(io::ErrorKind::PermissionDenied.into())}
    let path=root.join("installation.json");
    let meta=path.symlink_metadata()?;
    if !meta.is_file() || meta.len()>1<<20{return Err(io::ErrorKind::PermissionDenied.into())}
    let mut bytes=Vec::new();
    fs::File::open(path)?.take(1_048_577).read_to_end(&mut bytes)?;
    if bytes.len() as u64!=meta.len() || digest(&bytes)!=pin{return Err(io::ErrorKind::PermissionDenied.into())}
    let spec:Installation=serde_json::from_slice(&bytes)?;
    let expected=if cfg!(windows){"triai-embed-worker.exe"}else{"triai-embed-worker"};
    if spec.launcher.file!=Path::new(expected)
        || std::env::current_exe()?.canonicalize()?!=root.join(expected).canonicalize()?{
        return Err(io::ErrorKind::PermissionDenied.into())
    }
    Ok(())
}

impl Asset {
    fn path(&self,root:&Path)->io::Result<PathBuf>{
        let mut path=root.to_owned();
        for part in self.file.components(){
            let Component::Normal(name)=part else{return Err(io::ErrorKind::InvalidInput.into())};
            path.push(name);
            let meta=fs::symlink_metadata(&path)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // Reject reparse points (including junctions), alternate data
                // streams and Win32 path aliases before the next component.
                let name=name.to_str().ok_or(io::ErrorKind::InvalidInput)?;
                if meta.file_attributes() & 0x400 != 0 || name.contains(':') || name.ends_with([' ','.']){
                    return Err(io::ErrorKind::PermissionDenied.into())
                }
            }
            if meta.is_symlink(){
                return Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        if !path.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(path)
    }
    fn check(&self, root: &Path) -> io::Result<PathBuf> {
        let path=self.path(root)?;
        let mut file = fs::File::open(&path)?;
        let mut hash = Sha256::new();
        if io::copy(&mut file, &mut hash)? == 0 || format!("{:x}", hash.finalize()) != self.sha256 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(path)
    }

    /// Verify the exact in-memory payload handed to the tokenizer or ONNX.
    pub fn read_verified(&self,root:&Path)->io::Result<Vec<u8>>{
        let bytes=fs::read(self.path(root)?)?;
        if bytes.is_empty()||digest(&bytes)!=self.sha256{
            return Err(io::ErrorKind::InvalidData.into())
        }
        Ok(bytes)
    }
}

pub fn preflight(root: &Path, bytes: &[u8], trusted_key: &str) -> io::Result<Installation> {
    if bytes.len()>1_048_576 || digest(bytes) != trusted_key {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let spec: Installation = serde_json::from_slice(bytes)?;
    if spec.model.trim().is_empty()
        || spec.license_id.trim().is_empty()
        || !(1..=65536).contains(&spec.dimensions)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let root = root.canonicalize()?;
    TokenizerBundle::load(&root,&spec.tokenizer)?;
    let mut assets=std::collections::BTreeSet::new();
    for file in [
        &spec.license,
        &spec.tokenizer,
        &spec.weights,
        &spec.runtime,
        &spec.launcher,
    ] {
        if !assets.insert(file.check(&root)?){
            return Err(io::ErrorKind::InvalidInput.into())
        }
    }
    Ok(spec)
}

fn validated(reply: Reply, key: &str, request: &str, dim: usize) -> io::Result<Vec<f32>> {
    if reply.manifest != key
        || reply.request != request
        || reply.vector.len() != dim
        || reply.vector.iter().any(|v| !v.is_finite())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(reply.vector)
}

/// Invoke only the preinstalled launcher's local fastembed entrypoint.
/// The launcher owns ONNX loading and must recheck the manifest before use.
pub fn embed(
    root: &Path,
    manifest: &[u8],
    trusted_key: &str,
    text: &str,
    timeout: Duration,
) -> io::Result<Vec<f32>> {
    embed_guarded(root, manifest, trusted_key, text, timeout, || true)
}

/// Authorize again after hashing model assets and before releasing any
/// input to the worker. A revoked job never contributes a vector.
pub fn embed_guarded(
    root: &Path,
    manifest: &[u8],
    trusted_key: &str,
    text: &str,
    timeout: Duration,
    authorized: impl Fn() -> bool,
) -> io::Result<Vec<f32>> {
    encode(root,manifest,trusted_key,text,timeout,&authorized,None)
}

/// The installed host retains the asset locks for the entire native session.
/// Per-store consent is checked separately on every request. This capability
/// is never deserialized from a user request, selection or repository.
pub trait InstalledWorker: Send + Sync {
    fn authorized(&self, root:&Path, manifest:&str)->bool;
}

/// Both the built-in restricted launcher and native transports use the same
/// pinned model, request digest, byte limits and response validation.
pub fn encode(
    root:&Path, manifest:&[u8], trusted_key:&str, text:&str, timeout:Duration,
    authorized:&dyn Fn()->bool, worker:Option<&dyn InstalledWorker>,
) -> io::Result<Vec<f32>> {
    if text.trim().is_empty() || text.len() > 1_048_576 || timeout.is_zero() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !authorized() || worker.is_some_and(|host|!host.authorized(root,trusted_key)){
        return Err(io::ErrorKind::PermissionDenied.into())
    }
    let root = root.canonicalize()?;
    let spec = preflight(&root, manifest, trusted_key)?;
    let request = digest(text.as_bytes());
    let original=std::str::from_utf8(manifest).map_err(|_|io::ErrorKind::InvalidData)?;
    let payload = serde_json::to_vec(&serde_json::json!({"format":"triai-embed/1","text":text,
        "request":request,"installation":original}))?;
    if payload.len()>8_388_608{return Err(io::ErrorKind::InvalidInput.into())}
    let authorized=||authorized() && worker.is_none_or(|host|host.authorized(&root,trusted_key));
    if worker.is_some() && (!root.ends_with("staged/assets/model") || !authorized()){
        return Err(io::ErrorKind::PermissionDenied.into())
    }
    let mut command=Command::new(root.join(&spec.launcher.file));
    command.arg(if worker.is_some(){"--triai-installed-embed"}else{"--triai-offline-embed"})
        .env_clear()
        .current_dir(&root)
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("TRIAI_MODEL_MANIFEST", trusted_key)
        .env("ORT_DYLIB_PATH", root.join(&spec.runtime.file))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if worker.is_none(){isolation::restrict(&mut command)?}
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    if !authorized() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut child=command.spawn()?;
    if !authorized() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let start = Instant::now();
    let writer = thread::spawn(move || input.write_all(&payload));
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        output
            .take(4_194_305)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let mut next_check = Duration::from_millis(100);
    loop {
        let status=match child.try_wait(){
            Ok(status)=>status,
            Err(error)=>{
                let _=child.kill();
                let _=child.wait();
                let _=writer.join();
                let _=reader.join();
                return Err(error);
            }
        };
        if let Some(status) = status {
            if !status.success() {
                let _=writer.join();
                let _=reader.join();
                return Err(io::Error::other("embedding worker failed"));
            }
            break;
        }
        let elapsed = start.elapsed();
        let revoked = elapsed >= next_check && !authorized();
        if elapsed >= next_check {
            next_check = elapsed.saturating_add(Duration::from_millis(100));
        }
        if revoked || elapsed >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _=writer.join();
            let _=reader.join();
            let reason = if revoked { io::ErrorKind::PermissionDenied } else { io::ErrorKind::TimedOut };
            return Err(reason.into());
        }
        thread::sleep(Duration::from_millis(5));
    }
    writer
        .join()
        .map_err(|_| io::Error::other("worker input failed"))??;
    let bytes = reader
        .join()
        .map_err(|_| io::Error::other("worker output failed"))??;
    if bytes.len() > 4_194_304 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if !authorized() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    validated(
        serde_json::from_slice(&bytes)?,
        trusted_key,
        &request,
        spec.dimensions,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const BUNDLE:&[u8]=br#"{"tokenizer":{"v":123456789012345678901234},"config":{},"special_tokens_map":{},"tokenizer_config":{}}"#;
    #[test]
    fn tokenizer_binds_all_four_files_without_rounding(){
        let tmp=tempfile::tempdir().unwrap();
        let load=|bytes:&[u8]|{
            fs::write(tmp.path().join("tok"),bytes).unwrap();
            TokenizerBundle::load(tmp.path(),&Asset{file:"tok".into(),sha256:digest(bytes)})
        };
        assert_eq!(load(BUNDLE).unwrap().tokenizer.get(),r#"{"v":123456789012345678901234}"#);
        assert!(load(br#"{"tokenizer":{},"config":{},"special_tokens_map":{}}"#).is_err());
        assert!(load(br#"{"tokenizer":{},"config":{},"special_tokens_map":{},"tokenizer_config":null}"#).is_err());
    }
    #[test]
    fn local_asset_preflight_refuses_missing_license_and_modified_weights() {
        let dir = tempfile::tempdir().unwrap();
        let asset = |name: &str| {
            let bytes=if name=="tokenizer"{BUNDLE}else{name.as_bytes()};
            fs::write(dir.path().join(name),bytes).unwrap();
            Asset {
                file: name.into(),
                sha256: digest(bytes),
            }
        };
        let spec = Installation {
            model: "test".into(),
            license_id: "fixture".into(),
            dimensions: 2,
            license: asset("license"),
            weights: asset("weights"),
            runtime: asset("runtime"),
            tokenizer: asset("tokenizer"),
            launcher: asset("worker"),
        };
        let bytes = serde_json::to_vec_pretty(&spec).unwrap();
        let key = digest(&bytes);
        let check = || preflight(dir.path(), &bytes, &key);
        assert!(check().is_ok());
        let query="调用链";
        let request=digest(query.as_bytes());
        let payload=serde_json::to_vec(&serde_json::json!({
            "format":"triai-embed/1","text":query,"request":request,
            "installation":std::str::from_utf8(&bytes).unwrap()
        })).unwrap();
        let mut reply=Vec::new();
        serve(dir.path(),&key,payload.as_slice(),&mut reply,|installed,text|{
            assert_eq!(text,query);
            assert_eq!(installed.model,"test");
            Ok(vec![0.25,0.75])
        }).unwrap();
        for invalid in [vec![1.0],vec![f32::NAN,1.0],vec![0.0,f32::INFINITY]]{
            let mut out=Vec::new();
            assert!(serve(dir.path(),&key,payload.as_slice(),&mut out,|_,_|Ok(invalid)).is_err());
            assert!(out.is_empty());
        }
        assert_eq!(validated(serde_json::from_slice(&reply).unwrap(),&key,&request,2).unwrap(),vec![0.25,0.75]);
        assert!(preflight(dir.path(), &bytes, "untrusted").is_err());
        for asset in [&spec.weights,&spec.tokenizer,&spec.runtime,&spec.launcher,&spec.license]{
            let file=dir.path().join(&asset.file);
            let original=asset.read_verified(dir.path()).unwrap();
            fs::write(&file,"bad").unwrap();
            assert!(check().is_err());
            assert!(asset.read_verified(dir.path()).is_err());
            assert!(serve(dir.path(),&key,payload.as_slice(),io::sink(),|_,_|panic!("changed asset loaded")).is_err());
            fs::write(file,original).unwrap();
        }
        fs::remove_file(dir.path().join("license")).unwrap();
        assert!(check().is_err());
        assert!(serve(dir.path(),&key,payload.as_slice(),io::sink(),|_,_|panic!("unlicensed model loaded")).is_err());
    }

    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    #[test]
    fn isolated_pipe_binds_requests_and_times_out_without_downloading(){
        use std::os::unix::fs::{PermissionsExt,symlink};
        let tmp=tempfile::tempdir().unwrap();
        let root=tmp.path();
        let asset=|name:&str,bytes:&[u8]|{
            fs::write(root.join(name),bytes).unwrap();
            Asset{file:name.into(),sha256:digest(bytes)}
        };
        let query="知识快照";
        // A tiny protocol fixture, not an embedding model. Only shell
        // built-ins are needed. The real launcher owns ONNX inference.
        let script=format!(r#"#!/bin/sh
[ "$1" = --triai-offline-embed ] || exit 3
[ "$HF_HUB_OFFLINE" = 1 ] && [ "$TRANSFORMERS_OFFLINE" = 1 ] || exit 4
IFS= read -r payload || :
[ -n "$payload" ] || exit 5
printf '{{"manifest":"%s","request":"{}","vector":[0.25,0.75]}}' "$TRIAI_MODEL_MANIFEST"
"#,digest(query.as_bytes()));
        let mut spec=Installation{
            model:"pipe-test".into(),license_id:"fixture".into(),dimensions:2,
            license:asset("LICENSE",b"fixture"),tokenizer:asset("tok",BUNDLE),
            runtime:asset("runtime",b"stub"),weights:asset("weights",b"empty fixture"),
            launcher:asset("worker",script.as_bytes()),
        };
        fs::set_permissions(root.join("worker"),fs::Permissions::from_mode(0o700)).unwrap();
        let run=|spec:&Installation,text:&str,timeout|{
            let bytes=serde_json::to_vec(spec).unwrap();
            embed(root,&bytes,&digest(&bytes),text,timeout)
        };
        let timeout=Duration::from_secs(10);
        assert_eq!(run(&spec,query,timeout).unwrap(),vec![0.25,0.75]);
        assert_eq!(run(&spec,"different",timeout).unwrap_err().kind(),io::ErrorKind::InvalidData);
        spec.launcher=asset("worker",b"#!/bin/sh\nwhile :; do :; done\n");
        assert_eq!(run(&spec,query,Duration::from_millis(100)).unwrap_err().kind(),io::ErrorKind::TimedOut);
        symlink("tok",root.join("alias")).unwrap();
        spec.tokenizer.file="alias".into();
        assert_eq!(run(&spec,query,timeout).unwrap_err().kind(),io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn replies_are_bound_to_manifest_request_and_dimension() {
        let reply = |v| Reply {
            manifest: "m".into(),
            request: "r".into(),
            vector: v,
        };
        assert_eq!(
            validated(reply(vec![0.1, 0.2]), "m", "r", 2).unwrap(),
            vec![0.1, 0.2]
        );
        for v in [vec![0.1], vec![0.1, f32::NAN], vec![f32::INFINITY, 0.0]] {
            assert!(validated(reply(v), "m", "r", 2).is_err());
        }
        assert!(validated(reply(vec![1.0]), "m", "stale", 1).is_err());
    }
}
