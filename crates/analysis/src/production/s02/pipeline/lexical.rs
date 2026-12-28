//! Recompute the per-file intern table from the original syntax and rebase
//! only validated positions. A package-local Nat is never a public key.
use super::{Collected, File, Invocation, Language, Scope, fields::{Error, Fields, Source}};
use crate::{
    compiler::delivery::Pinned,
    contract::{Report, location},
    production::s02::{Input, syntax_source},
    publish::Key,
    symbols::Key as Local,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Nat, identity_key};

fn parts<const N: usize>(key: &str, file: &str) -> Result<[String; N], Error> {
    let values: Vec<String> = serde_json::from_str(key).map_err(|_| Error::Identity)?;
    if identity_key(&values) != key || values.first().map(String::as_str) != Some(file) {
        return Err(Error::Identity);
    }
    values.try_into().map_err(|_| Error::Identity)
}

fn crosswalk(
    scope: &Scope, file: &File, data: &[u8], local_file: &Nat, report: &Report,
    names: &BTreeMap<Local, Nat>,
) -> Result<BTreeMap<Nat, Key>, Error> {
    let tag = serde_json::to_string(&(&file.slot, &file.path)).map_err(|_| Error::Identity)?;
    let blob = identity_key(&[format!("{:x}", Sha256::digest(data))]);
    let public_file = identity_key(&[&tag, &blob]);
    let target = &scope.group.target;
    let public_target = identity_key(&[&scope.snapshot, &target.platform, &target.name]);
    let text = std::str::from_utf8(data).map_err(|_| Error::Source)?;
    let positions = location::File::new(1.into(), data, &Nat::from(data.len() as u64))
        .map_err(|_| Error::Source)?;
    let mut dictionary = BTreeMap::from([(local_file.clone(), ("file".into(), public_file.clone()))]);
    let mut scopes = BTreeMap::new();
    let mut children = BTreeSet::new();
    let mut occurrences = BTreeMap::new();
    for ((table, row), span) in &report.facts {
        if span.is_empty() || text.get(span.clone()).is_none() { return Err(Error::Source); }
        match (table.as_str(), row.as_slice()) {
            ("scopeFile", [id, owner]) if owner == local_file => {
                if scopes.insert(id, span).is_some() { return Err(Error::Identity); }
            }
            ("scopeLink", [child, kind, parent]) if *kind == Nat::from(0) => {
                if scopes.get(child) != Some(&span) || !scopes.contains_key(parent)
                    || !children.insert(child) { return Err(Error::Identity); }
            }
            ("rangeAt", [id, owner, lo, hi]) if owner == local_file => {
                if *lo != Nat::from(span.start as u64) || *hi != Nat::from(span.end as u64)
                    || occurrences.insert(id, span).is_some()
                { return Err(Error::Source); }
            }
            ("lexical", [id, parent, role]) => {
                let role = if *role == Nat::from(0) { "decl" } else if *role == Nat::from(1) {
                    "ref"
                } else { return Err(Error::Identity) };
                let key = identity_key(&[local_file.to_string(), span.start.to_string(),
                    span.end.to_string(), role.to_owned(), "0".to_owned()]);
                if occurrences.get(id) != Some(&span) || !scopes.contains_key(parent)
                    || names.get(&Local::Occurrence(key)) != Some(id)
                { return Err(Error::Identity); }
            }
            ("spelling", [id, name, namespace]) => {
                let raw = &text[span.clone()];
                if raw.trim().is_empty() || occurrences.get(id) != Some(&span)
                    || names.get(&Local::Name(raw.to_owned())) != Some(name)
                    || !["value","type"].into_iter().any(|n| names.get(&Local::Namespace(n)) == Some(namespace))
                { return Err(Error::Identity); }
            }
            ("bodyScope", [owner, body]) if occurrences.contains_key(owner)
                && scopes.get(body) == Some(&span) => {}
            ("exported", [id]) if occurrences.get(id) == Some(&span) => {}
            _ => return Err(Error::Projection),
        }
    }
    if scopes.len() != children.len() + 1 { return Err(Error::Incomplete); }
    let owner = local_file.to_string();
    for (key, id) in names {
        let public = match key {
            Local::Name(name) => ("name".into(), identity_key(&[name])),
            Local::Namespace(space) => ("namespace".into(), identity_key(&[*space])),
            Local::Scope(raw) => {
                let [_, start, end, syntax] = parts::<4>(raw, &owner)?;
                let span = scopes.get(id).ok_or(Error::Identity)?;
                if start != span.start.to_string() || end != span.end.to_string() || syntax.is_empty() {
                    return Err(Error::Identity);
                }
                let key = if children.contains(id) {
                    identity_key(&[&public_target, &public_file, &start, &end, &syntax])
                } else {
                    identity_key(&[&public_target, &public_file])
                };
                ("scope".into(), key)
            }
            Local::Occurrence(raw) => {
                let [_, start, end, role, ordinal] = parts::<5>(raw, &owner)?;
                let span = *occurrences.get(id).ok_or(Error::Identity)?;
                if start != span.start.to_string() || end != span.end.to_string()
                    || !matches!(role.as_str(), "decl" | "ref") || ordinal != "0"
                { return Err(Error::Identity); }
                // The installed syntax publisher uses local file 1, qualified
                // by the dependency slot, raw repository path and blob.
                let (local, _) = positions.occurrence(&1.into(), 0.into(), span.clone(), &role, 0)
                    .map_err(|_| Error::Source)?;
                ("occurrence".into(), identity_key(&[&tag, &blob, &local]))
            }
        };
        if dictionary.insert(id.clone(), public).is_some() { return Err(Error::Identity); }
    }
    if dictionary.values().collect::<BTreeSet<_>>().len() != dictionary.len() {
        return Err(Error::Identity);
    }
    Ok(dictionary)
}

impl Collected {
    /// The host independently approves the grammar, action/target mapping,
    /// observed invocation and resulting crosswalk. This does not close lookup.
    pub fn automatic_lexical_fields(
        &self, source: Source<'_>, grammar: tree_sitter::Language,
        approve: impl FnOnce(&Scope, &File, &Invocation, &Report, &BTreeMap<Nat, Key>) -> bool,
    ) -> Result<Fields, Error> {
        let file = source.file;
        let scope = &self.scope;
        if self.missing.contains(file) || !scope.revisions.contains_key(file)
            || scope.snapshot != source.workspace.snapshot().fingerprint()
        { return Err(Error::Scope); }
        let accepted = self.package.compiler.get(file).ok_or(Error::Incomplete)?;
        let syntax = self.package.syntax.get(file).ok_or(Error::Incomplete)?;
        let archive = accepted.archive();
        let call = &archive.invocation;
        let data = source.workspace.source(file.slot.as_deref(), &file.path).ok_or(Error::Source)?;
        let pinned = Pinned::open(source.workspace, file, source.manifest, scope.language,
            &call.producer, &call.version).map_err(|_| Error::Scope)?;
        if archive.language != scope.language || !archive.report.success || !archive.gaps.is_empty()
            || !accepted.uncovered().is_empty() || !syntax.lexical.diagnostics.is_empty()
            || call.workspace_fingerprint != scope.snapshot
            || pinned.request().map_err(|_| Error::Scope)?.invocation() != call
        { return Err(Error::Incomplete); }
        let mut parser = match scope.language {
            Language::ArkTs => crate::arkts::syntax::load(grammar),
            Language::Cangjie => crate::cangjie::syntax::load(grammar),
        }.map_err(|_| Error::Projection)?;
        let mut local = BTreeMap::new();
        let input = Input {file, invocation:call.clone(), source:data};
        let replay = syntax_source(&mut parser, &self.package.fingerprint, &mut local, &input, accepted)
            .map_err(|_| Error::Projection)?;
        if replay.file != syntax.file || replay.lexical != syntax.lexical || replay.nodes != syntax.nodes
            || replay.imports != syntax.imports || replay.exports != syntax.exports
            || replay.receivers != syntax.receivers
            || local.iter().any(|(k,id)| self.package.dictionary.get(k) != Some(id))
        { return Err(Error::Projection); }
        let dictionary = crosswalk(scope, file, data, &syntax.file, &replay.lexical, &local)?;
        self.lexical_fields(source, &dictionary, |_, file, dictionary|
            approve(scope, file, call, &replay.lexical, dictionary))
    }
}
