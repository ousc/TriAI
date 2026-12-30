//! Navigation only. These local candidates are never written to the knowledge
//! store and must not be used as proof of overload resolution or execution.
use super::{
    Source,
    source_types::{Symbol, SymbolRole},
};
use std::collections::BTreeMap;
use triai_core::package::Nat;

fn arity(masked: &str, raw: &str) -> Option<usize> {
    let start = masked.find('(')?;
    if !masked[..start].trim().is_empty() {
        return None;
    }
    let mut depth = vec![];
    let mut count = 0;
    for (i, c) in masked.bytes().enumerate().skip(start + 1).take(8192) {
        match c {
            b'(' => depth.push(b')'),
            b'{' => depth.push(b'}'),
            b'[' => depth.push(b']'),
            b')' if depth.is_empty() => {
                return Some(count + usize::from(!raw[start + 1..i].trim().is_empty()));
            }
            b')' | b'}' | b']' => {
                if depth.pop() != Some(c) {
                    return None;
                }
            }
            b',' if depth.is_empty() => count += 1,
            b'<' | b'>' | b';' => return None,
            _ => {}
        }
    }
    None
}

fn pairs(masked: &str, raw: &str, mut items: Vec<&Symbol>) -> Option<Vec<(Nat, Nat)>> {
    items.sort_by_key(|v| v.start);
    let mut declarations = BTreeMap::new();
    let mut calls = Vec::new();
    let mut blocks = vec![0];
    let mut at = 0;
    for s in items {
        for (i, b) in masked.as_bytes()[at..s.start].iter().enumerate() {
            match b {
                b'{' => blocks.push(at + i + 1),
                b'}' => {
                    blocks.pop()?;
                }
                _ => {}
            }
        }
        at = s.start;
        if masked.get(s.start..s.end)? != s.spelling {
            continue;
        }
        let Some(n) = arity(&masked[s.end..], &raw[s.end..]) else {
            continue;
        };
        let prefix = masked[..s.start].trim_end();
        match s.role {
            SymbolRole::Declaration => {
                if prefix.split_whitespace().next_back() != Some("func") {
                    continue;
                }
                declarations
                    .entry((*blocks.last()?, s.spelling.as_str(), n))
                    .or_insert_with(Vec::new)
                    .push(&s.occurrence);
            }
            SymbolRole::UnresolvedCall { .. } => {
                let this = prefix.strip_suffix('.').is_some_and(|p| {
                    p.trim_end()
                        .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                        .next()
                        == Some("this")
                });
                if !this && prefix.ends_with('.') {
                    continue;
                }
                calls.push((blocks.clone(), s, n, this));
            }
        }
    }
    let mut out = vec![];
    for (enclosing, s, n, this) in calls {
        for scope in enclosing.into_iter().rev().skip(1) {
            if this && scope == 0 {
                break;
            }
            if let Some(candidates) = declarations.get(&(scope, s.spelling.as_str(), n)) {
                if let [id] = candidates.as_slice() {
                    out.push((s.occurrence.clone(), (*id).clone()))
                }
                break;
            }
        }
    }
    Some(out)
}

pub(super) fn local(files: &BTreeMap<Nat, Source>, symbols: &[Symbol]) -> Vec<(Nat, Nat)> {
    let mut groups = BTreeMap::new();
    for s in symbols {
        groups.entry(&s.file).or_insert_with(Vec::new).push(s);
    }
    let mut out = vec![];
    for (id, items) in groups {
        let Some(file) = files.get(id) else { continue };
        if !file.name().ends_with(".cj") {
            continue;
        }
        let Some(masked) = crate::setup::browse::usages::mask_source(file.body, "cj") else {
            continue;
        };
        if let Some(rows) = pairs(&masked, file.body, items) {
            out.extend(rows)
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scope_receiver_and_arity() {
        let raw = "class A { func f(x:Int){} func g(){ this.f(2); alt.f(2); f(2,3); f(3) } } class B { func g(){ f(3) } }";
        let symbols = raw
            .match_indices("f(")
            .enumerate()
            .map(|(i, (start, _))| Symbol {
                file: Nat::from(1u64),
                occurrence: Nat::from(i as u64 + 1),
                spelling: "f".to_string(),
                start,
                end: start + 1,
                role: if i == 0 {
                    SymbolRole::Declaration
                } else {
                    SymbolRole::UnresolvedCall {
                        site: Nat::from(i as u64 + 10),
                        start,
                        end: start + 4,
                    }
                },
            })
            .collect::<Vec<_>>();
        let matched = pairs(raw, raw, symbols.iter().collect()).unwrap();
        assert_eq!(
            matched,
            vec![
                (Nat::from(2u64), Nat::from(1u64)),
                (Nat::from(5u64), Nat::from(1u64))
            ]
        );
    }
}
