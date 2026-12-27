//! Offline domain checks shared by the CLI and build tools.

pub mod balanced;
pub mod honey;
pub mod horn;
pub mod incremental;
pub mod interpreter;
pub mod paths;
pub mod plan;
pub mod query;
pub mod search;
pub mod session;
mod special;
pub mod typed;
pub mod workspace;
use std::collections::BTreeSet;

pub const SIGNATURES: &str = include_str!("../../../lean/model/columns.txt");

/// Verify the embedded catalog without access to a checkout or a network.
pub fn check_catalog(catalog: &str) -> Result<(usize, usize), &'static str> {
    let mut predicates = BTreeSet::new();
    let mut columns = 0;
    for line in catalog.lines() {
        let (name, params) = line
            .strip_suffix(')')
            .and_then(|s| s.split_once('('))
            .ok_or("malformed signature")?;
        if !identifier(name) || !predicates.insert(name) {
            return Err("bad or duplicate predicate");
        }
        let mut arity = 0;
        for param in params.split(',') {
            // The catalog records the first use, which can be a numeric literal.
            let param = param.trim();
            if !identifier(param)
                && (param.is_empty() || !param.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err("invalid parameter");
            }
            arity += 1;
        }
        if arity > 6 {
            return Err("too many parameters");
        }
        columns += arity;
    }
    if (predicates.len(), columns) != (162, 425) {
        return Err("unexpected catalog size");
    }
    Ok((predicates.len(), columns))
}

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_catalog_is_complete() {
        assert_eq!(check_catalog(SIGNATURES), Ok((162, 425)));
    }
    #[test]
    fn reject_corrupt_catalog() {
        for input in [
            "",
            "foo()",
            "a(x)\na(y)",
            "bad(x",
            "foo(1x)",
            "foo(a,b,c,d,e,f,g)",
        ] {
            assert!(check_catalog(input).is_err());
        }
    }
}

pub mod package;
