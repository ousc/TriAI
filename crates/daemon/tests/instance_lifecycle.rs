//! Linux lifecycle tests use only private stores owned by the test runner.
#![cfg(target_os = "linux")]

use std::{
    fs::{self, Permissions},
    io::{self, ErrorKind, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt, symlink},
        net::{UnixListener, UnixStream},
        process::ExitStatusExt,
    },
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use triai_daemon::instance::Instance;

const ROOTS: [&str; 4] = ["store", "store", "alias", "alias/child/.."];
const SLOT: &str = "TRIAI_TEST_INSTANCE_SLOT";
const LIMIT: Duration = Duration::from_secs(15);

fn store() -> tempfile::TempDir {
    // Short path for sockaddr_un. The IPC path never leaves this private tree.
    let tmp = tempfile::tempdir_in("/tmp").unwrap();
    fs::set_permissions(tmp.path(), Permissions::from_mode(0o700)).unwrap();
    fs::create_dir_all(tmp.path().join("store/child")).unwrap();
    fs::set_permissions(tmp.path().join("store"), Permissions::from_mode(0o700)).unwrap();
    symlink("store", tmp.path().join("alias")).unwrap();
    tmp
}

struct Contender(Child);

impl Drop for Contender {
    fn drop(&mut self) {
        // Also reap a blocked helper if an assertion in the parent fails.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < LIMIT, "instance helper did not respond");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "helper spawned only by concurrent_processes_and_crash_recovery"]
fn instance_contender() {
    let Some(slot) = std::env::var_os(SLOT) else { return };
    let index: usize = slot.to_str().unwrap().parse().unwrap();
    let root = ROOTS[index];
    fs::File::create_new(format!("{index}.ready")).unwrap();
    let mut start = [0];
    io::stdin().read_exact(&mut start).unwrap();
    assert_eq!(start, [1]);
    match Instance::acquire(root) {
        Err(e) => {
            assert_eq!(e.kind(), ErrorKind::AddrInUse);
            fs::File::create_new(format!("{index}.busy")).unwrap();
        }
        Ok(instance) => {
            assert_eq!(instance.root(), fs::canonicalize("store").unwrap());
            fs::File::create_new(format!("{index}.owner")).unwrap();
            let peer = instance.accept().unwrap();
            assert_eq!(peer.uid(), rustix::process::geteuid().as_raw());
            peer.into_stream().write_all(&[index as u8]).unwrap();
            // Remain alive until the parent kills this instance without Drop.
            io::stdin().read_exact(&mut start).unwrap();
            panic!("unexpected second start signal");
        }
    }
}

#[test]
fn concurrent_processes_and_crash_recovery() {
    let tmp = store();
    let root = tmp.path().join("store");
    let alias = tmp.path().join("alias");
    let socket = root.join(".triai-ipc/local.sock");
    let mut contenders: Vec<_> = (0..ROOTS.len()).map(|i| {
        Contender(Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "instance_contender"])
            .env_clear().env(SLOT, i.to_string()).current_dir(tmp.path())
            .stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap())
    }).collect();
    let marked = |i: usize, state: &str| tmp.path().join(format!("{i}.{state}")).exists();
    wait_until(|| (0..ROOTS.len()).all(|i| marked(i, "ready")));
    for helper in &mut contenders {
        helper.0.stdin.as_mut().unwrap().write_all(&[1]).unwrap();
    }
    wait_until(|| (0..ROOTS.len()).all(|i| marked(i, "owner") ^ marked(i, "busy")));
    let owners: Vec<_> = (0..ROOTS.len()).filter(|&i| marked(i, "owner")).collect();
    assert_eq!(owners.len(), 1);
    let owner = owners[0];
    for (i, helper) in contenders.iter_mut().enumerate() {
        if i != owner {
            wait_until(|| helper.0.try_wait().unwrap().is_some());
            assert!(helper.0.wait().unwrap().success());
        }
    }
    assert_eq!(fs::metadata(root.join(".triai-ipc")).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(&socket).unwrap().mode() & 0o777, 0o600);
    assert_eq!(Instance::acquire(&root).unwrap_err().kind(), ErrorKind::AddrInUse);
    let mut peer = Instance::connect(&alias).unwrap().into_stream();
    peer.set_read_timeout(Some(LIMIT)).unwrap();
    let mut answer = [0];
    peer.read_exact(&mut answer).unwrap();
    assert_eq!(answer, [owner as u8]);
    let child = &mut contenders[owner].0;
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGKILL));
    assert!(fs::symlink_metadata(&socket).unwrap().file_type().is_socket());
    assert_eq!(Instance::connect(&root).unwrap_err().kind(), ErrorKind::ConnectionRefused);
    let restarted = Instance::acquire(&alias).unwrap();
    assert_eq!(restarted.endpoint(), socket);
    let client = Instance::connect(&root).unwrap();
    assert_eq!(restarted.accept().unwrap().uid(), client.uid());
    drop(restarted);
    assert!(!socket.exists());
}

#[test]
fn reject_unsafe_paths_and_preserve_live_or_replaced_endpoints() {
    let tmp = store();
    let root = tmp.path().join("store");
    let run = root.join(".triai-ipc");
    let socket = run.join("local.sock");
    let refused = || {
        assert_eq!(Instance::acquire(&root).unwrap_err().kind(), ErrorKind::PermissionDenied);
        assert_eq!(Instance::connect(&root).unwrap_err().kind(), ErrorKind::PermissionDenied);
    };
    fs::set_permissions(&root, Permissions::from_mode(0o770)).unwrap();
    refused();
    assert!(!run.exists());
    fs::set_permissions(&root, Permissions::from_mode(0o700)).unwrap();
    symlink(tmp.path(), &run).unwrap();
    refused();
    assert!(!tmp.path().join("local.sock").exists());
    fs::remove_file(&run).unwrap();
    fs::create_dir(&run).unwrap();
    fs::set_permissions(&run, Permissions::from_mode(0o750)).unwrap();
    refused();
    fs::set_permissions(&run, Permissions::from_mode(0o700)).unwrap();
    let target = tmp.path().join("untouched");
    fs::write(&target, b"original").unwrap();
    symlink(&target, &socket).unwrap();
    refused();
    assert_eq!(fs::read_link(&socket).unwrap(), target);
    fs::remove_file(&socket).unwrap();
    let live = UnixListener::bind(&socket).unwrap();
    fs::hard_link(&socket, tmp.path().join("link")).unwrap();
    refused();
    fs::remove_file(tmp.path().join("link")).unwrap();
    assert_eq!(Instance::acquire(&root).unwrap_err().kind(), ErrorKind::AddrInUse);
    assert!(UnixStream::connect(&socket).is_ok());
    drop(live);
    let active = Instance::acquire(&root).unwrap();
    fs::rename(&socket, run.join("old")).unwrap();
    let replacement = UnixListener::bind(&socket).unwrap();
    let inode = fs::metadata(&socket).unwrap().ino();
    drop(active);
    assert_eq!(fs::metadata(&socket).unwrap().ino(), inode);
    assert!(UnixStream::connect(&socket).is_ok());
    drop(replacement);
    fs::remove_file(&socket).unwrap();
    fs::rename(&target, &socket).unwrap();
    refused();
    assert_eq!(fs::read(&socket).unwrap(), b"original");
}
