//! R49 carries two IDs in the change archive. Resolve its old endpoint in
//! the separately pinned baseline by canonical identity and an exact R04
//! witness. Neither a matching number nor a matching display name suffices.
use super::{BTreeMap, BTreeSet, Binding, Difference, Error, Nat};
use std::sync::Arc;
use triai_core::package::Package;

type Key = Arc<(String, String)>;

pub(super) struct Position {
    key: Key,
    file: Key,
    blob: Key,
    range: [Nat; 3],
    args: [Nat; 2],
}

impl Position {
    fn summary(&self, workspace: &str, release: &str) -> Result<serde_json::Value, Error> {
        let honey = crate::reader::wire::handle(workspace, release, "R04", &self.args)?;
        Ok(serde_json::json!({
            "args": [self.args[0].to_string(), self.args[1].to_string()],
            "honey_id": honey
        }))
    }
}

fn index(package: &Package, budget: usize, check: &impl Fn() -> Result<(), Error>)
    -> Result<BTreeMap<Nat, Position>, Error>
{
    let mut result = BTreeMap::new();
    // Optional projection. Never truncate an index: a later row could
    // invalidate uniqueness. Keep unadorned judgements on large packages.
    if package.rows.len().saturating_add(package.dictionary.len()) > budget {
        return Ok(result);
    }
    let mut ranges = BTreeMap::new();
    let mut blobs = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    for (i, (name, args)) in package.rows.iter().enumerate() {
        if i % 1024 == 0 { check()?; }
        match (name.as_str(), args.as_slice()) {
            ("fileIn", [_, file, _, blob]) => {
                blobs.entry(file).and_modify(|v| *v = None).or_insert(Some(blob));
            }
            ("rangeAt", [id, file, lo, hi]) => {
                ranges.entry(id).and_modify(|v| *v = None).or_insert(Some((file, lo, hi)));
            }
            ("byteSize", [blob, size]) => {
                sizes.entry(blob).and_modify(|v| *v = None).or_insert(Some(size));
            }
            _ => {}
        }
    }
    if ranges.is_empty() { return Ok(result); }
    let mut keys = BTreeMap::new();
    for (i, (id, kind, key)) in package.dictionary.iter().enumerate() {
        if i % 1024 == 0 { check()?; }
        if ranges.contains_key(id) || blobs.contains_key(id) || sizes.contains_key(id) {
            keys.insert(id, Arc::new((kind.clone(), key.clone())));
        }
    }
    for (i, (id, range)) in ranges.into_iter().enumerate() {
        if i % 1024 == 0 { check()?; }
        let Some((file, lo, hi)) = range else { continue };
        let Some(&Some(blob)) = blobs.get(file) else { continue };
        let Some(&Some(size)) = sizes.get(blob) else { continue };
        if lo > hi || hi > size { continue; }
        let (Some(k), Some(f), Some(b)) = (keys.get(id), keys.get(file), keys.get(blob))
            else { continue };
        result.insert(id.clone(), Position {
            key: k.clone(), file: f.clone(), blob: b.clone(),
            range: [lo.clone(), hi.clone(), size.clone()],
            args: [file.clone(), id.clone()],
        });
    }
    Ok(result)
}

pub(super) fn baseline(package: &Package, budget: usize, check: &impl Fn() -> Result<(), Error>)
    -> Result<BTreeMap<Key, Position>, Error>
{
    let mut by_identity = BTreeMap::new();
    for (i, p) in index(package, budget, check)?.into_values().enumerate() {
        if i % 1024 == 0 { check()?; }
        if by_identity.insert(p.key.clone(), p).is_some() { return Ok(BTreeMap::new()); }
    }
    Ok(by_identity)
}

pub(super) fn pairs(
    baseline: &BTreeMap<Key, Position>, archive: &Package, rows: &[Difference],
    workspace: &str, binding: &Binding, budget: usize, check: &impl Fn() -> Result<(), Error>,
) -> Result<BTreeMap<String, String>, Error> {
    let mut links = BTreeMap::new();
    let positions = index(archive, budget, check)?;
    if positions.is_empty() { return Ok(links); }
    let mut denied = BTreeSet::new();
    for (i, row) in rows.iter().enumerate() {
        if i % 1024 == 0 { check()?; }
        if let Difference::Judgement(a, b, false) = row { denied.insert((a, b)); }
    }
    for (i, row) in rows.iter().enumerate() {
        if i % 1024 == 0 { check()?; }
        let Difference::Judgement(a, b, true) = row else { continue };
        if denied.contains(&(a, b)) { continue; }
        let (Some(old), Some(after)) = (positions.get(a), positions.get(b)) else { continue };
        let Some(before) = baseline.get(&old.key) else { continue };
        if old.file != before.file || old.blob != before.blob || old.range != before.range {
            continue;
        }
        let key = row.encode();
        let mut value: serde_json::Value = serde_json::from_str(&key).map_err(|_| Error::Internal)?;
        value["anchors"] = serde_json::json!({
            "before": before.summary(workspace, &binding.releases[0])?,
            "after": after.summary(workspace, &binding.releases[1])?
        });
        links.insert(key, value.to_string());
    }
    Ok(links)
}
