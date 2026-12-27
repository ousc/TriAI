//! Copy an approved installation into the unpublished store. Paths below
//! the fixed installation root are interpreted only after checking the pin.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt}},
    path::{Component, Path, PathBuf},
};
use triai_search::embedding::{Installation, preflight};

const ERROR: &str = "STORE_MODEL";
const MANIFEST: &str = "installation.json";
const MAX: u64 = 1 << 20;
type Result<T> = std::result::Result<T, &'static str>;

fn anchor(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

fn directory(path: &Path) -> Result<File> {
    let dir = super::private_dir(path).map_err(|_| ERROR)?;
    if dir.metadata().map_err(|_| ERROR)?.mode() & 0o7777 != 0o700 { return Err(ERROR); }
    Ok(dir)
}

fn create(parent: &File, name: &Path, shared: bool) -> Result<File> {
    let path = anchor(parent).join(name);
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => parent.sync_all().map_err(|_| ERROR)?,
        Err(e) if shared && e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(ERROR),
    }
    directory(&path)
}

// Walk one component at a time. Never follow an asset directory symlink,
// even when several approved assets share the same subdirectory.
fn parent(root: &File, path: &Path, writing: bool) -> Result<File> {
    let mut dir = root.try_clone().map_err(|_| ERROR)?;
    let mut parts = path.components();
    let Some(Component::Normal(_)) = parts.next_back() else { return Err(ERROR) };
    for part in parts {
        let Component::Normal(name) = part else { return Err(ERROR) };
        dir = if writing {
            create(&dir, Path::new(name), true)?
        } else {
            directory(&anchor(&dir).join(name))?
        };
    }
    Ok(dir)
}

fn read(root: &File, path: &Path, mode: u32) -> Result<File> {
    let dir = parent(root, path, false)?;
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(anchor(&dir).join(path.file_name().ok_or(ERROR)?)).map_err(|_| ERROR)?;
    let meta = file.metadata().map_err(|_| ERROR)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != mode || meta.len() == 0 {
        return Err(ERROR);
    }
    Ok(file)
}

fn verified(dir: &File, pin: &str) -> Result<(Vec<u8>, Vec<(PathBuf, u32, File)>)> {
    let mut bytes = Vec::new();
    read(dir, Path::new(MANIFEST), 0o600)?.take(MAX + 1)
        .read_to_end(&mut bytes).map_err(|_| ERROR)?;
    if bytes.len() as u64 > MAX || format!("{:x}", Sha256::digest(&bytes)) != pin {
        return Err(ERROR);
    }
    let spec: Installation = serde_json::from_slice(&bytes).map_err(|_| ERROR)?;
    let mut files = Vec::new();
    for (asset, mode) in [
        (spec.license, 0o600), (spec.tokenizer, 0o600), (spec.weights, 0o600),
        (spec.runtime, 0o600), (spec.launcher, 0o700),
    ] {
        let file = read(dir, &asset.file, mode)?;
        files.push((asset.file, mode, file));
    }
    preflight(&anchor(dir), &bytes, pin).map_err(|_| ERROR)?;
    Ok((bytes, files))
}

pub(super) fn stage(root: &Path, pin: &str, profile: &serde_json::Value) -> Result<()> {
    let exe = std::env::current_exe().map_err(|_| ERROR)?;
    let bin = exe.parent().filter(|p| p.ends_with("bin")).ok_or(ERROR)?;
    let source = bin.parent().ok_or(ERROR)?.join("lib/triAI/model");
    if source.canonicalize().map_err(|_| ERROR)? != source { return Err(ERROR); }
    // Profiles may reject overlap, but can never supply the model location.
    for repo in profile["repositories"].as_array().ok_or(ERROR)? {
        let path = Path::new(repo["path"].as_str().ok_or(ERROR)?);
        if path.starts_with(&source) || source.starts_with(path) { return Err(ERROR); }
    }
    let (manifest, files) = verified(&directory(&source)?, pin)?;
    let stage = directory(root)?;
    let models = create(&stage, Path::new("search-models"), false)?;
    let dest = create(&models, Path::new(pin), false)?;
    for (path, mode, input) in files {
        let dir = parent(&dest, &path, true)?;
        let mut output = OpenOptions::new().write(true).create_new(true).mode(0o600)
            .open(anchor(&dir).join(path.file_name().ok_or(ERROR)?)).map_err(|_| ERROR)?;
        let size = input.metadata().map_err(|_| ERROR)?.len();
        if io::copy(&mut input.take(size.saturating_add(1)), &mut output).map_err(|_| ERROR)? != size {
            return Err(ERROR);
        }
        output.set_permissions(fs::Permissions::from_mode(mode)).map_err(|_| ERROR)?;
        output.sync_all().and_then(|_| dir.sync_all()).map_err(|_| ERROR)?;
    }
    super::write_private(&anchor(&dest).join(MANIFEST), &manifest)?;
    dest.sync_all().map_err(|_| ERROR)?;
    verified(&dest, pin)?;
    if !super::same(&models, &anchor(&stage).join("search-models"))
        || !super::same(&dest, &anchor(&models).join(pin)) { return Err(ERROR); }
    Ok(())
}
