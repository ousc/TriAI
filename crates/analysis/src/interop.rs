//! R31. Native signatures from a language report are independent of the
//! linker/debugger and loader records. A file name is not an artifact ID.
use crate::{contract::Report, runtime};
use std::{collections::BTreeSet, ops::Range};
use triai_core::package::{Nat, Row};

pub mod native;

pub struct Foreign {
    pub declaration: Nat,
    pub symbol: Nat,
    pub abi: Nat,
    pub layout: Nat,
    pub result: Nat,
    pub span: Range<usize>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Span,
    Duplicate,
    Build,
    InvalidReport,
}
pub fn signatures(source: &str, foreign: &[Foreign]) -> Result<Report, Error> {
    let mut seen = BTreeSet::new();
    let mut out = Report::default();
    for f in foreign {
        if source
            .get(f.span.clone())
            .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Span);
        }
        if !seen.insert(&f.declaration) {
            return Err(Error::Duplicate);
        }
        out.facts.push((
            (
                "foreignSig".into(),
                vec![
                    f.declaration.clone(),
                    f.symbol.clone(),
                    f.abi.clone(),
                    f.layout.clone(),
                    f.result.clone(),
                ],
            ),
            f.span.clone(),
        ));
    }
    Ok(out)
}

pub struct Artifacts {
    pub linker: Vec<Row>,
    pub loader: Vec<Row>,
}
/// Process independently authenticated linker and loader reports. Their
/// provenance is kept separate, even if both describe the same library.
pub fn artifacts(
    build: &Nat,
    linker: &runtime::Report,
    loader: &runtime::Report,
) -> Result<Artifacts, Error> {
    if build != &linker.header().build
        || build != &loader.header().build
        || linker.header().deployment != loader.header().deployment
    {
        return Err(Error::Build);
    }
    let linker = runtime::abi::project(linker).map_err(|_| Error::InvalidReport)?;
    let loader = runtime::abi::project(loader).map_err(|_| Error::InvalidReport)?;
    if linker.iter().any(|(n, _)| n == "loaded") || loader.iter().any(|(n, _)| n != "loaded") {
        return Err(Error::InvalidReport);
    }
    Ok(Artifacts { linker, loader })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotations::test_declaration;
    use serde_json::json;
    #[test]
    fn loading_and_signature_match_are_both_necessary() {
        let plan = triai_core::plan::Plan::embedded().unwrap();
        let ids: Vec<_> = (0..=2).map(Nat::from).collect();
        for (loaded, layout, debug, expected) in [
            (1, 1, true, true),
            (2, 1, true, false),
            (1, 0, true, false),
            (1, 1, false, false),
        ] {
            let language = signatures(
                "foreign",
                &[Foreign {
                    declaration: 0.into(),
                    symbol: 1.into(),
                    abi: 1.into(),
                    layout: 1.into(),
                    result: 0.into(),
                    span: 0..7,
                }],
            )
            .unwrap();
            let loader =
                test_declaration(json!({"instance":0,"loaded":[[0,loaded]],"artifacts":[]}));
            let origins = if debug { json!([[1, 1]]) } else { json!([]) };
            let linker = test_declaration(json!({"instance":0,"loaded":[],"artifacts":[
                {"library":1,"exports":[{"symbol":1,"abi":1,"layout":layout,"result":0}],"origins":origins},
                {"library":2,"exports":[{"symbol":1,"abi":1,"layout":1,"result":0}],"origins":[[1,2]]}
            ]}));
            let a = artifacts(&0.into(), &linker, &loader).unwrap();
            let rows: Vec<_> = language
                .facts
                .into_iter()
                .map(|(r, _)| r)
                .chain(a.linker)
                .chain(a.loader)
                .collect();
            let e = triai_core::interpreter::Evaluator::new(&plan, &ids, &rows, 2_000_000).unwrap();
            assert_eq!(e.member("R31", &[0, 0, 1].map(Nat::from)), Ok(expected));
            assert_eq!(e.member("R31", &[0, 0, 2].map(Nat::from)), Ok(loaded == 2));
            assert!(artifacts(&0.into(), &loader, &linker).is_err());
        }
    }
}
