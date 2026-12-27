//! Explicit test-only handoff from the verified cross-repository scenario.
//! Never export the private catalog, a checkout, or a desktop authorization.
use super::*;
use serde_json::Value as Json;
use std::os::{fd::AsRawFd, unix::fs::MetadataExt};

fn private_empty(path: &Path) -> fs::File {
    assert!(path.is_absolute(), "expected an absolute export directory");
    assert_eq!(path.canonicalize().unwrap(), path, "use a physical directory");
    let directory = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .unwrap();
    let meta = directory.metadata().unwrap();
    assert_eq!(meta.uid(), rustix::process::geteuid().as_raw());
    assert_eq!(meta.mode() & 0o7777, 0o700);
    assert!(fs::read_dir(pinned(&directory)).unwrap().next().is_none(), "export requires an empty directory");
    directory
}

fn pinned(directory: &fs::File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
}

pub(super) fn if_requested(root: &Path, package: &Package, commits: &[String; 2], edge: &Json) {
    let Some(path) = env::var_os("TRIAI_FIRST_RUN_EXPORT") else { return };
    let directory = private_empty(Path::new(&path));
    let initial = serde_json::to_vec(package).unwrap();
    // The public service used this exact policy, independently of the
    // in-process archive reader used to verify both original objects.
    let policy = fs::read(root.join("installed/policy.json")).unwrap();
    let selection: Json = serde_json::from_slice(&policy).unwrap();
    assert_eq!(selection["workspace"], "w");
    assert_eq!(selection["replay"], false);
    assert_eq!(selection["approved"], json!({(RELEASE):digest(&initial)}));
    assert_eq!(package.release, RELEASE);
    let mut names = package.sources.iter().filter(|s| s.0.0 == "calleeName");
    let ((_, fields), object, start, end, _) = names.next().unwrap();
    assert!(names.next().is_none());
    assert_eq!(fields[0].to_string(), edge["site"]);
    let original = &package.objects.iter().find(|(id, _)| id == object).unwrap().1;
    assert_eq!(original.as_slice(), cross::APP);
    let (lo, hi) = (num(start), num(end));
    assert_eq!(&original[lo..hi], b"lookup");
    let manifest = serde_json::to_vec(&json!({
        "schema":"triai-first-run/1","workspace":"w","release":RELEASE,
        "repository":"app","dependency":"lib","slot":"api",
        "app_commit":commits[0],"lib_commit":commits[1],
        "app_sha256":digest(cross::APP),"lib_sha256":digest(cross::LIB),
        "package_sha256":digest(&initial),"policy_sha256":digest(&policy),
        "caller":edge["caller"],"target":edge["target"],"site":edge["site"],
        "callee":edge["callee"],"honey_id":edge["honey_id"],
        "offset":lo.to_string(),"length":(hi-lo).to_string()
    })).unwrap();
    // Publish the manifest last. A failed write never overwrites a prior run.
    for (name, data) in [
        ("initial.json", &initial),
        ("policy.json", &policy),
        ("manifest.json", &manifest),
    ] {
        let mut file = fs::OpenOptions::new()
            .write(true).create_new(true).mode(0o600)
            .open(pinned(&directory).join(name)).unwrap();
        file.write_all(data).unwrap();
        file.sync_all().unwrap();
    }
    directory.sync_all().unwrap();
    println!("TRIAI_FIRST_RUN_MANIFEST_SHA256={}", digest(&manifest));
}
