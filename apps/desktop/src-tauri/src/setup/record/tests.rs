use super::*;
use rustix::fs::{flock, FlockOperation};
use serde_json::json;
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::PathBuf,
};

fn fixture() -> (tempfile::TempDir, PathBuf, Value) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let dir = base.join("app/config/selection");
    // Neither path needs to exist. No tests grant the profile access to Git.
    let profile = json!({
        "schema":"triai-selection/1",
        "repositories":[
            {"path":base.join("app-src"),"device":"1","inode":"7","name":"app-src",
             "branch":"feature/查询","commit":"a".repeat(40)},
            {"path":base.join("api"),"device":"1","inode":"8","name":"api",
             "branch":"main","commit":"b".repeat(64)}
        ]
    });
    (temp, dir, profile)
}

#[test]
fn first_save_only_private_survives_missing_sources_and_explicit_clear() {
    let (_temp, dir, profile) = fixture();
    assert_eq!(load(&dir), Ok(None));
    clear(&dir).unwrap();
    assert!(!dir.exists());
    create(&dir, &profile).unwrap();
    let path = dir.join("profile.json");
    assert_eq!(dir.metadata().unwrap().mode() & 0o7777, 0o700);
    assert_eq!(path.metadata().unwrap().mode() & 0o7777, 0o600);
    assert_eq!(path.metadata().unwrap().nlink(), 1);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let mut single = profile.clone();
    single["repositories"].as_array_mut().unwrap().pop();
    assert_eq!(create(&dir, &single), Err("STALE"));
    assert_eq!(load(&dir), Ok(Some(profile)));
    fs::write(dir.join("unrelated"), b"keep").unwrap();
    clear(&dir).unwrap();
    clear(&dir).unwrap();
    assert_eq!(fs::read(dir.join("unrelated")).unwrap(), b"keep");
    assert_eq!(load(&dir), Ok(None));
    create(&dir, &single).unwrap();
    assert_eq!(load(&dir), Ok(Some(single)));
}

#[test]
fn invalid_profiles_do_not_create_a_directory() {
    let (_temp, dir, profile) = fixture();
    for (field, value) in [
        ("name", "other"), ("branch", "../invalid"), ("branch", "a\u{202e}b"),
        ("commit", "ABC"), ("inode", "07"), ("inode", "8"), ("device", "-1"),
        ("path", "/app/../app-src"), ("path", "relative/app-src"), ("secret", "extra"),
    ] {
        let mut bad = profile.clone();
        bad["repositories"][0][field] = json!(value);
        assert_eq!(create(&dir, &bad), Err("BAD_REPOSITORY"), "{field}");
    }
    for bad in [
        json!({"schema":"triai-selection/1","repositories":[]}),
        json!({"schema":"triai-selection/2","repositories":profile["repositories"]}),
        json!({"schema":"triai-selection/1","repositories":profile["repositories"],"extra":false}),
    ] {
        assert_eq!(create(&dir, &bad), Err("BAD_REPOSITORY"));
    }
    assert!(!dir.exists());
}

#[test]
fn malformed_duplicate_oversized_or_public_receipts_are_not_replaced_or_removed() {
    let (_temp, dir, profile) = fixture();
    create(&dir, &profile).unwrap();
    let path = dir.join("profile.json");
    let valid = fs::read_to_string(&path).unwrap();
    let duplicate = valid.replacen('{', "{\"schema\":\"triai-selection/1\",", 1);
    for bytes in ["{}".to_owned(), duplicate, " ".repeat(32769)] {
        fs::write(&path, &bytes).unwrap();
        assert!(load(&dir).is_err());
        assert!(create(&dir, &profile).is_err());
        assert!(clear(&dir).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    }
    fs::write(&path, &valid).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    assert!(load(&dir).is_err());
    assert!(clear(&dir).is_err());
    fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
    assert!(load(&dir).is_err());
    assert!(clear(&dir).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), valid);
}

#[test]
fn profile_and_ancestor_links_never_forward_access() {
    let (temp, dir, profile) = fixture();
    create(&dir, &profile).unwrap();
    let path = dir.join("profile.json");
    let moved = temp.path().join("other");
    fs::rename(&path, &moved).unwrap();
    let original = fs::read(&moved).unwrap();
    for link in [true, false] {
        if link { symlink(&moved, &path).unwrap(); }
        else { fs::hard_link(&moved, &path).unwrap(); }
        assert!(load(&dir).is_err());
        assert!(create(&dir, &profile).is_err());
        assert!(clear(&dir).is_err());
        assert_eq!(fs::read(&moved).unwrap(), original);
        fs::remove_file(&path).unwrap();
    }
    let alias = temp.path().canonicalize().unwrap().join("alias");
    symlink(dir.parent().unwrap(), &alias).unwrap();
    assert!(create(&alias.join("selection"), &profile).is_err());
    assert!(!path.exists());
}

#[test]
fn competing_writer_is_busy_even_while_final_name_is_absent() {
    let (_temp, dir, profile) = fixture();
    create(&dir, &profile).unwrap();
    clear(&dir).unwrap();
    let lock = File::open(&dir).unwrap();
    flock(&lock, FlockOperation::NonBlockingLockExclusive).unwrap();
    assert_eq!(load(&dir), Err("BUSY"));
    assert_eq!(create(&dir, &profile), Err("BUSY"));
    assert_eq!(clear(&dir), Err("BUSY"));
    // Match Locked::drop. Another test may fork while this descriptor is
    // open, so closing this copy alone need not release the directory lock.
    flock(&lock, FlockOperation::Unlock).unwrap();
    drop(lock);
    create(&dir, &profile).unwrap();
}
