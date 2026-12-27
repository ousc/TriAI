//! Authenticate the installed producer and its inputs without launching them.
//! Keep the returned handles alive throughout the caller's use of these paths.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};
use triai_daemon::windows_policy::pin_resource;

const DENY: &str = "FORBIDDEN";
const PROGRAM_LIMIT: u64 = 1 << 30;
const MANIFEST_LIMIT: u64 = 65536;
const SYNTAX: &str = "grammar/triai-syntax.exe";
const NOTICE: &str = "grammar/THIRD-PARTY-NOTICES.txt";

#[derive(Deserialize)]
struct Asset {
    path: String,
    kind: String,
    sha256: String,
    license: String,
    license_sha256: String,
    redistribute: bool,
}

fn digest(value: Option<&str>) -> Result<&str, &'static str> {
    value.filter(|s| {
        s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }).ok_or(DENY)
}

fn spelling(path: &Path) -> Result<&str, &'static str> {
    let text = path.to_str().ok_or(DENY)?;
    Ok(text.strip_prefix(r"\\?\").unwrap_or(text))
}

fn hold<'a>(pins: &'a mut Vec<File>, path: &Path) -> Result<&'a File, &'static str> {
    // The final handle is the file itself. Its ancestors stay pinned against
    // deletion and redirection, including the local volume root.
    let chain = pin_resource(path).map_err(|_| DENY)?;
    if chain.is_empty() { return Err(DENY); }
    pins.extend(chain);
    pins.last().ok_or(DENY)
}

fn verify(pins: &mut Vec<File>, path: &Path, expected: &str, limit: u64) -> Result<(), &'static str> {
    let file = hold(pins, path)?;
    let size = file.metadata().map_err(|_| DENY)?.len();
    if !(1..=limit).contains(&size) { return Err(DENY); }
    let mut hash = Sha256::new();
    let read = io::copy(&mut file.take(size + 1), &mut hash).map_err(|_| DENY)?;
    if read != size || format!("{:x}", hash.finalize()) != expected { return Err(DENY); }
    Ok(())
}

fn grammar(pins: &mut Vec<File>, stage: &Path, expected: &str) -> Result<(), &'static str> {
    let manifest = hold(pins, &stage.join("resources.json"))?;
    let mut bytes = Vec::new();
    manifest.take(MANIFEST_LIMIT + 1).read_to_end(&mut bytes).map_err(|_| DENY)?;
    if bytes.len() as u64 > MANIFEST_LIMIT || format!("{:x}", Sha256::digest(&bytes)) != expected {
        return Err(DENY);
    }
    let assets: Vec<Asset> = serde_json::from_slice(&bytes).map_err(|_| DENY)?;
    let mut entries = assets.iter().filter(|entry| entry.path.eq_ignore_ascii_case(SYNTAX));
    let entry = entries.next().ok_or(DENY)?;
    if entries.next().is_some() || entry.path != SYNTAX || entry.kind != "grammar"
        || entry.license != NOTICE || !entry.redistribute
    {
        return Err(DENY);
    }
    // Never open a manifest-supplied path. The producer independently checks
    // the pinned manifest against its own language versions and source locks.
    let dir = stage.join("assets").join("grammar");
    verify(pins, &dir.join("triai-syntax.exe"), digest(Some(&entry.sha256))?, PROGRAM_LIMIT)?;
    verify(pins, &dir.join("THIRD-PARTY-NOTICES.txt"), digest(Some(&entry.license_sha256))?, 16 << 20)
}

pub(super) fn pin(resources: &Path) -> Result<(PathBuf, PathBuf, String, Vec<File>), &'static str> {
    if env::var_os("TRIAI_INITIAL_HOST").is_some() || env::var_os("TRIAI_LOCAL_MODEL_SHA256").is_some() {
        return Err(DENY);
    }
    let manifest = digest(option_env!("TRIAI_INSTALLED_RESOURCES_SHA256"))?;
    let bootstrap = digest(option_env!("TRIAI_INSTALLED_BOOTSTRAP_SHA256"))?;
    let daemon = digest(option_env!("TRIAI_INSTALLED_DAEMON_SHA256"))?;
    let reader = digest(option_env!("TRIAI_INSTALLED_READER_SHA256"))?;
    if bootstrap == daemon || bootstrap == reader || reader == daemon { return Err(DENY); }

    let host = env::current_exe().map_err(|_| DENY)?;
    let bin = host.parent().ok_or(DENY)?;
    // NSIS installs all programs alongside the host. Compare the supplied
    // spelling before any I/O, without resolving UNC paths or junctions.
    if host.file_name().and_then(|s| s.to_str()) != Some("triai-desktop.exe")
        || spelling(bin)? != spelling(resources)?
    {
        return Err(DENY);
    }
    let mut pins = Vec::new();
    hold(&mut pins, &host)?;
    let program = bin.join("triai-bootstrap.exe");
    verify(&mut pins, &program, bootstrap, PROGRAM_LIMIT)?;
    verify(&mut pins, &bin.join("triai-daemon.exe"), daemon, PROGRAM_LIMIT)?;
    verify(&mut pins, &bin.join("triai-reader.exe"), reader, PROGRAM_LIMIT)?;
    let stage = bin.join("staged");
    grammar(&mut pins, &stage, manifest)?;
    Ok((program, stage, manifest.to_owned(), pins))
}
