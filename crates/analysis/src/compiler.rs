//! Offline compiler-export intake. A trusted language bridge emits one JSON
//! report per source. This module never launches an executable from a release.
pub mod bridge;
pub mod delivery;
use crate::contract::{Diagnostic, Language};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub producer: String,
    pub version: String,
    pub target: String,
    pub workspace_fingerprint: String,
    pub source_key: String,
    pub source_digest: [u8; 32],
    pub module_roots: Vec<String>,
    pub options: Vec<String>,
    /// Optional identity of a pinned external input, never a local install path.
    pub sdk: Option<String>,
    /// Logical name to immutable version for each declaration input.
    pub declarations: BTreeMap<String, String>,
}

impl Invocation {
    pub fn fingerprint(&self) -> [u8; 32] {
        Sha256::digest(serde_json::to_vec(self).expect("invocation has only string keys")).into()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Expansion {
    pub generated: String,
    pub generated_span: Range<usize>,
    pub source: Option<Range<usize>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Symbol {
    pub name: String,
    pub span: Range<usize>,
    pub resolved_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub invocation: [u8; 32],
    pub success: bool,
    /// Resolution order must survive archival.
    pub modules: Vec<String>,
    pub symbols: Vec<Symbol>,
    pub expansions: Vec<Expansion>,
    pub issues: Vec<(Range<usize>, String)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidManifest,
    WrongSource,
    Malformed,
    Stale,
    InvalidLocation,
}

#[derive(Debug)]
pub struct Archive {
    pub language: Language,
    pub invocation: Invocation,
    pub raw: Vec<u8>,
    pub report: Export,
    pub gaps: Vec<Diagnostic>,
}

/// Exact generated coordinates only. Nested expansions can overlap, and
/// multiple source spans may contribute to the same output. Neither case
/// permits guessing an origin from proximity or from report order.
pub(crate) type Origins=BTreeMap<(String,usize,usize),Option<Range<usize>>>;

impl Export {
    pub(crate) fn origins(&self)->Origins{
        let mut result=Origins::new();
        for e in &self.expansions {
            let key=(e.generated.clone(),e.generated_span.start,e.generated_span.end);
            result.entry(key).and_modify(|prior|{
                if *prior!=e.source{*prior=None;}
            }).or_insert_with(||e.source.clone());
        }
        result
    }
}

pub(crate) fn ingest(
    language: Language,
    call: &Invocation,
    source: &str,
    raw: &[u8],
) -> Result<Archive, Error> {
    if [
        &call.producer,
        &call.version,
        &call.target,
        &call.workspace_fingerprint,
        &call.source_key,
    ]
    .iter()
    .any(|s| s.trim().is_empty() || s.contains('\0'))
        || call.module_roots.iter().any(|s| s.trim().is_empty() || s.contains('\0'))
        || call.options.iter().any(|s|s.contains('\0'))
        || call.sdk.as_deref().is_some_and(|s|s.trim().is_empty() || s.contains('\0'))
        || call
            .declarations
            .iter()
            .any(|(k, v)| k.trim().is_empty() || v.trim().is_empty() || k.contains('\0') || v.contains('\0'))
    {
        return Err(Error::InvalidManifest);
    }
    if <[u8; 32]>::from(Sha256::digest(source.as_bytes())) != call.source_digest {
        return Err(Error::WrongSource);
    }
    let report: Export = serde_json::from_slice(raw).map_err(|_| Error::Malformed)?;
    if report.invocation != call.fingerprint() {
        return Err(Error::Stale);
    }
    if report.modules.iter().any(|name|name.trim().is_empty() || name.contains('\0')){
        return Err(Error::Malformed)
    }
    let mut gaps = Vec::new();
    let whole = 0..source.len();
    let mut gap = |span: Range<usize>, message: &str| -> Result<(), Error> {
        if source.get(span.clone()).is_none() || message.trim().is_empty() {
            return Err(Error::InvalidLocation);
        }
        gaps.push(Diagnostic {
            span,
            message: message.to_owned(),
        });
        Ok(())
    };
    if !report.success {
        gap(whole.clone(), "compiler failure")?;
    }
    for (span, message) in &report.issues {
        gap(span.clone(), message)?;
    }
    for symbol in &report.symbols {
        if symbol.name.trim().is_empty() || source.get(symbol.span.clone()) != Some(symbol.name.as_str()) {
            return Err(Error::InvalidLocation);
        }
        if symbol
            .resolved_type
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            gap(symbol.span.clone(), "unresolved type")?;
        }
    }
    for expansion in &report.expansions {
        if expansion.generated.trim().is_empty() || expansion.generated.contains('\0') || expansion.generated_span.is_empty() {
            return Err(Error::InvalidLocation);
        }
        if expansion.source.as_ref().is_some_and(|span|span.is_empty() || source.get(span.clone()).is_none()) {
            return Err(Error::InvalidLocation);
        }
    }
    for origin in report.origins().values(){
        if origin.is_none(){
            gap(whole.clone(), "unmapped generated code")?;
        }
    }
    if language == Language::ArkTs {
        for name in &report.modules {
            if !call.declarations.contains_key(name) {
                gap(whole.clone(), "unversioned module declaration")?;
            }
        }
    }
    Ok(Archive {
        language,
        invocation: call.clone(),
        raw: raw.to_vec(),
        report,
        gaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> (Invocation, Export) {
        let call = Invocation {
            producer: "bridge".into(),
            version: "1".into(),
            target: "app".into(),
            workspace_fingerprint: "lock".into(),
            source_key: "api".into(),
            source_digest: Sha256::digest(b"lookup").into(),
            module_roots: vec!["src".into(), "sdk".into()],
            options: vec!["debug".into()],
            sdk: None,
            declarations: BTreeMap::new(),
        };
        let report = Export {
            invocation: call.fingerprint(),
            success: true,
            modules: vec![],
            symbols: vec![Symbol {
                name: "lookup".into(),
                span: 0..6,
                resolved_type: Some("T".into()),
            }],
            expansions: vec![],
            issues: vec![],
        };
        (call, report)
    }
    #[test]
    fn cangjie_conditions_macro_and_failure() {
        use crate::cangjie::compiler::import;
        let (mut call, mut export) = input();
        let raw = serde_json::to_vec(&export).unwrap();
        let clean = import(&call, "lookup", &raw).unwrap();
        assert!(clean.gaps.is_empty());
        assert_eq!(clean.raw, raw);
        call.options[0] = "release".into();
        assert_eq!(import(&call, "lookup", &raw).unwrap_err(), Error::Stale);
        export.invocation = call.fingerprint();
        export.symbols.clear();
        export.success = false;
        export.issues.push((0..6, "unknown macro".into()));
        export.expansions.push(Expansion {
            generated: "generated.cj".into(),
            generated_span: 0..3,
            source: None,
        });
        let failed = import(&call, "lookup", &serde_json::to_vec(&export).unwrap()).unwrap();
        assert_eq!(failed.gaps.len(), 3);
        assert!(failed.report.symbols.is_empty());
        assert_eq!(clean.report.symbols.len(), 1);
    }
    #[test]
    fn arkts_sdk_order_declaration_and_generated_source() {
        use crate::arkts::compiler::import;
        let (mut call, mut export) = input();
        call.sdk = Some("sdk-1".into());
        export.invocation = call.fingerprint();
        export.modules.push("module".into());
        export.issues.push((2..4, "dynamic target".into()));
        export.expansions.push(Expansion {
            generated: "view".into(),
            generated_span: 0..1,
            source: None,
        });
        let raw = serde_json::to_vec(&export).unwrap();
        assert_eq!(import(&call, "lookup", &raw).unwrap().gaps.len(), 3);
        call.module_roots.reverse();
        assert_eq!(import(&call, "lookup", &raw).unwrap_err(), Error::Stale);
        call.module_roots.reverse();
        call.sdk = Some("sdk-2".into());
        assert_eq!(import(&call, "lookup", &raw).unwrap_err(), Error::Stale);
        call.declarations.insert("module".into(), "2".into());
        export.invocation = call.fingerprint();
        export.issues.clear();
        export.expansions[0].source = Some(0..2);
        assert!(
            import(&call, "lookup", &serde_json::to_vec(&export).unwrap())
                .unwrap()
                .gaps
                .is_empty()
        );
        export.expansions[0].source = Some(0..9);
        assert_eq!(
            import(&call, "lookup", &serde_json::to_vec(&export).unwrap()).unwrap_err(),
            Error::InvalidLocation
        );
    }
}
