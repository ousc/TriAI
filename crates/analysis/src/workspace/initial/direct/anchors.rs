//! Bind the closed import shape to the complete syntax observations. No
//! source position, file identity or declaration is inferred from spelling.
use super::*;
use crate::{
    contract::location,
    workspace::{capture::File, sync_build::file_id, sync_language::file_key},
};
use sha2::{Digest, Sha256};
use Value::{Id, Scalar};

fn unique<'a>(capture: &'a Capture, name: &str, span: &Range<usize>) -> Option<&'a [Value]> {
    let mut matches = capture.facts.iter().filter(|row| row.name == name && row.span == *span);
    let row = matches.next()?;
    matches.next().is_none().then_some(row.values.as_slice())
}

struct Syntax<'a> {
    capture: &'a Capture,
    tag: &'a str,
    file: Key,
    locations: location::File<'a>,
}

impl<'a> Syntax<'a> {
    fn new(capture: &'a Capture, tag: &'a str, slot: Option<&str>) -> Option<Self> {
        if capture.producer != "triai-syntax" || capture.bytes.len() > 65536
            || capture.version.len() != 64 || !capture.version.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        { return None; }
        let (mount, path): (Option<String>, Vec<u8>) = serde_json::from_str(tag).ok()?;
        if mount.as_deref() != slot || !path.ends_with(b".ets")
            || (slot.is_some() && path.as_slice() != b"api.ets")
            || file_id(&File { slot: mount, path }).ok()? != tag
        { return None; }
        let digest = format!("{:x}", Sha256::digest(&capture.bytes));
        if capture.object.0 != "blob" || capture.object.1 != identity_key(&[digest]) { return None; }
        let file = file_key(tag, &capture.object.1);
        let locations = location::File::new(1.into(), &capture.bytes, &(capture.bytes.len() as u64).into()).ok()?;
        Some(Self { capture, tag, file, locations })
    }

    fn occurrence(&self, span: &Range<usize>, role: &str) -> Option<Key> {
        let [Id(position), Id(file), Scalar(lo), Scalar(hi)] = unique(self.capture, "rangeAt", span)?
            else { return None };
        if file != &self.file || *lo != Nat::from(span.start as u64) || *hi != Nat::from(span.end as u64)
            || span.is_empty() { return None; }
        // Use the syntax adapter's local file number and ordinal only inside
        // its identity constructor. Neither becomes a package dictionary ID.
        let (local, _) = self.locations.occurrence(&1.into(), 0.into(), span.clone(), role, 0).ok()?;
        let expected = identity_key(&[self.tag, &self.capture.object.1, &local]);
        (position.0 == "occurrence" && position.1 == expected).then(|| position.clone())
    }
}

pub(super) fn checked(pair: &Pair<'_>) -> Option<Anchors> {
    // The expected rows below have distinct table/span pairs. Requiring
    // exact counts rules out extra observations without relying on row order.
    if pair.app.facts.len() != 5 || pair.lib.facts.len() != 1
        || pair.app.version != pair.lib.version { return None; }
    let app = Syntax::new(pair.app, &pair.app_tag, None)?;
    let lib = Syntax::new(pair.lib, &pair.lib_tag, Some("api"))?;
    let spans = &pair.spans;
    if &parse::parse(&pair.app.bytes, &pair.lib.bytes)? != spans { return None; }
    let owner = app.occurrence(&spans.owner, "decl")?;
    let site = app.occurrence(&spans.call, "call")?;
    let reference = app.occurrence(&spans.reference, "ref")?;
    let declaration = lib.occurrence(&spans.declaration, "decl")?;
    let [Id(caller), Id(name)] = unique(pair.app, "calleeName", &spans.reference)?
        else { return None };
    let [Id(token), Scalar(role)] = unique(pair.app, "tokenRole", &spans.call)?
        else { return None };
    if caller != &site || name != &reference || token != &site || *role != Nat::from(3) {
        return None;
    }
    Some(Anchors { owner, site, reference, declaration, app_file: app.file, lib_file: lib.file })
}
