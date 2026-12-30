use super::*;
use std::{fs, process::Command};

#[test]
fn local_and_managed_history_share_only_the_pinned_mirror() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let source = base.join("example");
    let cache = base.join("cache");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&cache).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("/usr/bin/git")
            .current_dir(&source)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    run(&["init", "--initial-branch=main", "--template="]);
    fs::create_dir(source.join("api")).unwrap();
    for text in ["first", "second"] {
        fs::write(source.join("api/item"), text).unwrap();
        fs::write(source.join("other"), text).unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", text]);
    }
    let tip = run(&["rev-parse", "HEAD"]);
    let profile = |path: &std::path::Path| {
        let root = Root::resolve(path).unwrap();
        crate::setup::pinned(
            &root,
            &refs::inspect(path).unwrap(),
            &json!({"branch":"main","commit":tip,"includeDirs":["api"]}),
        ).unwrap()
    };
    let row = profile(&source);
    let dirs = directory_scope(&row).unwrap();
    let mut stale = row.clone();
    stale["inode"] = json!("0");
    assert!(resolve_snapshot(&stale, || Ok(cache.clone())).is_err());
    let root = resolve_snapshot(&row, || Ok(cache.clone())).unwrap();
    assert!(root.path.starts_with(&cache));
    let managed = profile(&root.path);
    let again = resolve_snapshot(&managed, || panic!("managed root needs no import")).unwrap();
    assert!(again == root);
    fs::write(source.join("api/item"), "uncommitted").unwrap();
    assert_eq!(recent(&root, &tip).unwrap().len(), 2);
    let page = changes(&root, &tip, None, 0, &dirs).unwrap();
    assert_eq!(page["files"].as_array().unwrap().len(), 1);
    assert_eq!(page["files"][0]["path"], "api/item");
    let patch = changes(&again, &tip, Some("api/item"), 0, &dirs).unwrap();
    assert!(patch["patch"].as_str().unwrap().contains("+second"));
    assert_eq!(changes(&root, &tip, Some("other"), 0, &dirs), Err("FORBIDDEN"));
}
