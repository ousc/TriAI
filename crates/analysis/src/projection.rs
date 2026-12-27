//! Sidecars are immutable outputs of the trusted compiler bridge. They carry
//! release-local IDs assigned by the host, never arbitrary predicate names.
//! A projection only reports observations, not scope completeness.
use crate::{
    compiler::Archive,
    contract::{Diagnostic, Language, Report},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::ops::Range;
use triai_core::package::Nat;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record<T> {
    pub span: Range<usize>,
    pub event: T,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar<T> {
    invocation: [u8; 32],
    report: [u8; 32],
    events: Vec<Record<T>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Stale,
    InvalidBytes,
    WrongLanguage,
    InvalidSpan,
    FailedCompilation,
    Inconsistent,
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(
    language: Language,
    archive: &Archive,
    source: &str,
    bytes: &[u8],
) -> Result<Vec<Record<T>>, Error> {
    if archive.language != language {
        return Err(Error::WrongLanguage);
    }
    let sidecar: Sidecar<T> = serde_json::from_slice(bytes).map_err(|_| Error::InvalidBytes)?;
    if sidecar.invocation != archive.invocation.fingerprint()
        || sidecar.report != <[u8; 32]>::from(Sha256::digest(&archive.raw))
        || archive.invocation.source_digest != <[u8; 32]>::from(Sha256::digest(source.as_bytes()))
    {
        return Err(Error::Stale);
    }
    let original = crate::compiler::ingest(language, &archive.invocation, source, &archive.raw)
        .map_err(|_| Error::Stale)?;
    if archive.report != original.report || archive.gaps != original.gaps {
        return Err(Error::Inconsistent);
    }
    if !archive.report.success {
        return Err(Error::FailedCompilation);
    }
    for r in &sidecar.events {
        if source.get(r.span.clone()).is_none() {
            return Err(Error::InvalidSpan);
        }
    }
    Ok(sidecar.events)
}

pub(crate) fn begin(archive: &Archive) -> Report {
    Report {
        diagnostics: archive.gaps.clone(),
        ..Report::default()
    }
}

pub(crate) fn gap(report: &mut Report, span: &Range<usize>, reason: &str) {
    report.diagnostics.push(Diagnostic {
        span: span.clone(),
        message: reason.to_owned(),
    });
}

pub(crate) fn emit(report: &mut Report, span: &Range<usize>, predicate: &str, args: Vec<Nat>) {
    report
        .facts
        .push(((predicate.to_owned(), args), span.clone()));
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::*;
    use crate::compiler::{Export, Invocation};
    pub const SOURCE: &str = "symbol";
    pub fn row<const N: usize>(name: &str, ids: [u64; N]) -> triai_core::package::Row {
        (name.into(), ids.map(Nat::from).to_vec())
    }
    pub fn build() -> Vec<triai_core::package::Row> {
        vec![
            row("targetUnit", [0, 0]),
            row("memberOf", [0, 0]),
            row("buildPath", [0, 0, 0]),
            row("validTarget", [0]),
            row("fileIn", [0, 0, 0, 0]),
            row("byteSize", [0, 1]),
            row("rangeAt", [1, 0, 0, 1]),
            row("rangeAt", [2, 0, 0, 1]),
            row("lexical", [1, 0, 1]),
            row("lexical", [2, 0, 0]),
            row("spelling", [1, 0, 0]),
            row("spelling", [2, 0, 0]),
            row("completeScope", [0, 1]),
        ]
    }
    pub fn archive(language: Language) -> Archive {
        let call = Invocation {
            producer: "test".into(),
            version: "1".into(),
            target: "t".into(),
            workspace_fingerprint: "input".into(),
            source_key: "src".into(),
            source_digest: Sha256::digest(SOURCE.as_bytes()).into(),
            module_roots: vec![],
            options: vec![],
            sdk: Some("1".into()),
            declarations: Default::default(),
        };
        let report = Export {
            invocation: call.fingerprint(),
            success: true,
            modules: vec![],
            symbols: vec![],
            expansions: vec![],
            issues: vec![],
        };
        crate::compiler::ingest(
            language,
            &call,
            SOURCE,
            &serde_json::to_vec(&report).unwrap(),
        )
        .unwrap()
    }
    pub fn data(a: &Archive, events: &[serde_json::Value]) -> Vec<u8> {
        let events: Vec<_> = events
            .iter()
            .map(|event| serde_json::json!({"span":{"start":0,"end":6},"event":event}))
            .collect();
        serde_json::to_vec(&serde_json::json!({"invocation":a.invocation.fingerprint(),"report":<[u8;32]>::from(Sha256::digest(&a.raw)),"events":events})).unwrap()
    }
    pub fn has(out: &Report, name: &str, args: &[u64]) -> bool {
        out.facts.iter().any(|((n, v), _)| {
            n == name && v.iter().cloned().eq(args.iter().copied().map(Nat::from))
        })
    }
}
