use std::{env, process::Command};

fn git(args: &[&str]) -> Option<String> {
    let result = Command::new("git").args(args).output().ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn main() {
    println!("cargo:rerun-if-env-changed=TRIAI_COMMIT");
    let commit = env::var("TRIAI_COMMIT").ok().or_else(|| {
        for reference in ["HEAD", "packed-refs"]
            .into_iter()
            .chain(git(&["symbolic-ref", "-q", "HEAD"]).as_deref())
        {
            if let Some(path) = git(&["rev-parse", "--git-path", reference]) {
                if std::path::Path::new(&path).exists() {
                    println!("cargo:rerun-if-changed={path}");
                }
            }
        }
        git(&["rev-parse", "--verify", "HEAD"])
    });
    let revision = commit.as_deref().unwrap_or("unknown");
    if commit.is_some() {
        assert!(
            matches!(revision.len(), 40 | 64) && revision.bytes().all(|b| b.is_ascii_hexdigit()),
            "Expected full Git object ID"
        );
    }
    println!("cargo:rustc-env=TRIAI_REVISION={revision}");
}
