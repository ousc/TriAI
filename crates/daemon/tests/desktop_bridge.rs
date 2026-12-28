//! Exercise the host's production read bridge without a WebView or a GUI runtime.
//! Add --features native on Linux x86_64 to compare against the real service.
#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "../../../apps/desktop/src-tauri/src/policy.rs"]
mod policy;
// Match local::position_pipe's headless target. Use the actual launcher's
// private publication and allowlist checks for both requests and replies.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "../../../apps/desktop/src-tauri/src/setup/bootstrap"]
mod setup {
    mod approvals;
    mod unix;

    pub(crate) fn archive_allowed(
        request: &serde_json::Value,
        response: Option<(&serde_json::Value, u64)>,
    ) -> bool {
        unix::archive_allowed(request, response)
    }
}
#[path = "../../../apps/desktop/src-tauri/src/service/local.rs"]
mod local;

use local::Bridge;
use serde_json::{Value, json};

fn private_dir()->tempfile::TempDir {
    use std::{fs,os::unix::fs::PermissionsExt};
    let dir=tempfile::tempdir_in("/tmp").unwrap();
    fs::set_permissions(dir.path(),fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn request(id:&str) -> Value {
    json!({"id":id,"op":"context","args":{"workspace":"w","release":"demo"}})
}

#[test]
fn offline_and_retired_bridges_never_supply_results() {
    let dir = private_dir();
    let root = dir.path().to_owned();
    for bad in [
        Bridge::configured(None,Some("w".into())),
        Bridge::configured(Some(root.clone()),None),
        Bridge::configured(Some("relative".into()),Some("w".into())),
    ] {
        assert!(bad.grant().is_none());
        assert!(matches!(bad.prepare_read(request("1")),Err("FORBIDDEN")));
    }
    let bridge = Bridge::configured(Some(root),Some("w".into()));
    let read = bridge.prepare_read(request("1")).unwrap();
    assert_eq!(read(),Err("UNAVAILABLE"));
    let queued = bridge.prepare_read(request("2")).unwrap();
    bridge.disconnect();
    assert_eq!(queued(),Err("FORBIDDEN"));
    assert!(bridge.grant().is_none());
}

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
#[test]
fn real_daemon_matches_direct_read_and_revokes_existing_bridge() {
    use sha2::{Digest,Sha256};
    use std::{fs,io::Write,os::unix::fs::{MetadataExt,OpenOptionsExt},time::Duration};
    use triai_core::package::Package;
    use triai_daemon::{
        instance::Instance,
        protocol::{Hello,MAX_FRAME,Response,VERSION},
        service::{Policy,Service},
        transport::{read_frame,write_frame}
    };
    let dir = private_dir();
    let root = dir.path();
    let initial = include_bytes!("../../../fixtures/packages/minimal.json");
    let package = Package::parse(initial).unwrap();
    assert_eq!(package.release,"demo");
    let digest = format!("{:x}",Sha256::digest(serde_json::to_vec(&package).unwrap()));
    let private = |name:&str, bytes:&[u8]|{
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
            .open(root.join(name)).unwrap().write_all(bytes).unwrap();
    };
    private("initial.json",initial);
    private("policy.json",&serde_json::to_vec(&json!({
        "workspace":"w","replay":false,"approved":{"demo":digest}
    })).unwrap());
    let instance = Instance::acquire(root).unwrap();
    let policy = Policy::read(root,"w").unwrap();
    let svc = Service::open(&instance,policy.clone(),policy,env!("CARGO_BIN_EXE_triai-reader").into()).unwrap();
    std::thread::scope(|scope| {
        let serve = ||svc.serve_peer(instance.accept().unwrap()).unwrap();
        let observer = svc.catalog.connect("observer".into()).unwrap();
        let lease = svc.catalog.pin(&observer, "demo", "triai/1",
            std::time::Instant::now()+Duration::from_secs(300)).unwrap();
        let endpoint = || {
            let metadata = fs::symlink_metadata(instance.endpoint()).unwrap();
            (metadata.dev(), metadata.ino())
        };
        let original = endpoint();
        let worker = scope.spawn(serve);
        let mut peer = Instance::connect(root).unwrap().into_stream();
        peer.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        write_frame(&mut peer,&Hello{protocol:VERSION,max_frame:MAX_FRAME},256).unwrap();
        let limit = read_frame::<Hello>(&mut peer,256).unwrap().negotiate(true).unwrap().max_frame;
        // One independent, continuously open reader. Never reconnect it to
        // make an interrupted grant or a replacement service appear healthy.
        let direct = |peer:&mut std::os::unix::net::UnixStream,id:&str| {
            assert_eq!(endpoint(),original);
            assert_eq!(lease.revision(&observer).unwrap().id,"demo");
            write_frame(peer,&request(id),limit).unwrap();
            match read_frame::<Response>(peer,limit).unwrap() {
                Response::Success{id:actual,result} => {
                    assert_eq!(actual,id);
                    assert_eq!(result["workspace"],"w");
                    assert_eq!(result["release"],"demo");
                    result
                }
                other => panic!("independent read failed: {other:?}"),
            }
        };
        let pinned=direct(&mut peer,"1");

        let bridge = Bridge::configured(Some(root.into()),Some("w".into()));
        let old_generation=bridge.grant().unwrap().1.to_owned();
        let read = bridge.prepare_read(request("1")).unwrap();
        let first_window=scope.spawn(serve);
        assert_eq!(read().unwrap(),json!({"id":"1","result":pinned}));
        let queued=bridge.prepare_read(request("2")).unwrap();
        bridge.disconnect();
        assert_eq!(queued(),Err("FORBIDDEN"));
        first_window.join().unwrap();
        assert_eq!(direct(&mut peer,"2"),pinned);

        let reopened=Bridge::configured(Some(root.into()),Some("w".into()));
        assert_ne!(reopened.grant().unwrap().1,old_generation.as_str());
        let read=reopened.prepare_read(request("1")).unwrap();
        let second_window=scope.spawn(serve);
        assert_eq!(read().unwrap(),json!({"id":"1","result":pinned}));
        bridge.disconnect();
        drop(bridge);
        assert_eq!(direct(&mut peer,"3"),pinned);
        let mut missing = request("2");
        missing["args"]["release"] = json!("missing");
        assert_eq!(reopened.prepare_read(missing).unwrap()().unwrap(),json!({"id":"2","error":"NO_RELEASE"}));
        assert_eq!(reopened.prepare_read(request("3")).unwrap()().unwrap(),json!({"id":"3","result":pinned}));
        drop(peer);
        worker.join().unwrap();
        fs::remove_file(root.join("policy.json")).unwrap();
        assert_eq!(reopened.prepare_read(request("4")).unwrap()(),Err("FORBIDDEN"));
        assert!(reopened.grant().is_none());
        assert!(matches!(reopened.prepare_read(request("5")),Err("FORBIDDEN")));
        second_window.join().unwrap();
        svc.catalog.revoke(&observer).unwrap();
        assert!(lease.revision(&observer).is_err());
    });
}
