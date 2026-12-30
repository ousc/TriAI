//! Reuse local slices only when the entire file, point, build configuration,
//! and navigation interval (including an empty interval) agree. A closed call
//! can read another file, so it bypasses this cache until those reads are sealed.
use super::{Call, File, Path, Point, Result, Slice, bad, digest, fs, write_json};
use std::io::ErrorKind;

pub(super) struct Local<'a> {
    pub root: &'a Path,
    pub version: &'a str,
    pub hits: usize,
    pub misses: usize,
}

impl Local<'_> {
    pub fn get(
        &mut self,
        file: &File,
        hash: &str,
        point: &Point,
        interval: &[Call],
        compute: impl FnOnce() -> Slice,
    ) -> Result<Slice> {
        if interval.iter().any(|e| e.confirmed) {
            return Ok(compute());
        }
        let key = digest(&("local-only/v1", self.version, file, hash, point, interval));
        let path = self.root.join("local").join(&key[..2]).join(&key);
        match fs::read(&path) {
            Ok(bytes) => {
                let (tag, slice): (String, Slice) = serde_json::from_slice(&bytes)?;
                if tag != digest(&(&key, &slice)) || slice.calls.iter().any(|c| c.confirmed) {
                    return Err(bad("invalid local slice cache"));
                }
                self.hits += 1;
                Ok(slice)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let slice = compute();
                self.misses += 1;
                if !slice.calls.iter().any(|c| c.confirmed) {
                    fs::create_dir_all(path.parent().unwrap())?;
                    let tmp = path.with_extension(format!(
                        "{}-{:?}",
                        std::process::id(),
                        std::thread::current().id()
                    ));
                    write_json(tmp.clone(), &(digest(&(&key, &slice)), &slice))?;
                    fs::rename(tmp, path)?;
                }
                Ok(slice)
            }
            Err(e) => Err(e),
        }
    }
}
