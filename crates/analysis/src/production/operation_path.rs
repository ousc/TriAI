//! Bounded retrieval from one replayed source_inventory::read snapshot.
//! A candidate connects source observations, not selected build targets,
//! executed calls, compatible ABI signatures or resolved symbol identities.
//! Keep every competing occurrence. Never reuse truncated searches as misses.
use super::source_inventory::Site;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Budget {
    /// Counts inventory rows and join probes, even when they are rejected.
    pub max_steps: usize,
    pub max_paths: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_steps: 2_000_000,
            max_paths: 4096,
        }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Candidate<'a> {
    /// An operation enum mapped to an LLVM intrinsic, if a third mount has one.
    pub generated_call: Option<&'a Site>,
    pub tablegen: &'a Site,
    pub lowering: &'a Site,
    /// A literal platform-specific alias. Do not strip leading underscores.
    pub runtime_binding: &'a Site,
    /// An external symbol observation. This need not be a definition.
    pub target: Option<&'a Site>,
}

#[derive(Default, Debug, Serialize)]
pub struct Search<'a> {
    pub paths: Vec<Candidate<'a>>,
    pub truncated: bool,
    pub examined: usize,
}

fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn llvm(s: &str) -> Option<&str> {
    s.strip_prefix("llvm::Intrinsic::")
        .or_else(|| s.strip_prefix("Intrinsic::"))
        .filter(|n| identifier(n))
}
fn pair(site: &Site) -> Option<(&str, &str)> {
    site.name.split_once(" -> ")
}
type Pin<'a> = (&'a str, Option<&'a str>);
fn pin(site: &Site) -> Pin<'_> {
    (&site.tree, site.slot.as_deref())
}

/// Sites must come from the same bound release, not concatenated histories.
/// Slot identifies a mount. Tree identifies its version in that release.
/// Output follows inventory order and retains exact tree/blob/occurrence keys.
pub fn retrieve(sites: &[Site], budget: Budget) -> Search<'_> {
    let mut result = Search::default();
    macro_rules! probe {
        () => {{
            if result.examined >= budget.max_steps {
                result.truncated = true;
                return result;
            }
            result.examined += 1;
        }};
    }
    let mut declarations: BTreeMap<_, Vec<&Site>> = BTreeMap::new();
    let mut operations: BTreeMap<_, Vec<&Site>> = BTreeMap::new();
    let mut aliases: BTreeMap<_, Vec<(&Site, &str)>> = BTreeMap::new();
    let mut targets: BTreeMap<_, Vec<&Site>> = BTreeMap::new();
    let mut lowering = Vec::new();
    for site in sites {
        probe!();
        match site.kind.as_str() {
            "lowering-tablegen-declaration" => {
                if let Some(id) = site.name.strip_prefix("int_").filter(|s| identifier(s)) {
                    declarations.entry((pin(site), id)).or_default().push(site);
                }
            }
            "lowering-intrinsic-map" => {
                let Some((left, right)) = pair(site) else {
                    continue;
                };
                if let Some(id) = llvm(left).filter(|_| identifier(right)) {
                    lowering.push((site, id, right));
                } else if let (Some((owner, op)), Some(id)) = (left.rsplit_once("::"), llvm(right))
                {
                    if owner.rsplit("::").next() == Some("IntrinsicKind")
                        && identifier(op)
                        && right.starts_with("llvm::Intrinsic::")
                    {
                        operations.entry(id).or_default().push(site);
                    }
                }
            }
            "lowering-c-alias" | "lowering-asm-set" => {
                if let Some((entry, target)) = pair(site) {
                    if entry != target && identifier(entry) && identifier(target) {
                        aliases.entry(entry).or_default().push((site, target));
                    }
                }
            }
            "external-symbol" => {
                targets
                    .entry((pin(site), site.name.as_str()))
                    .or_default()
                    .push(site);
            }
            _ => {}
        }
    }
    for (map, id, entry) in lowering {
        probe!();
        let Some(decls) = declarations.get(&(pin(map), id)) else {
            continue;
        };
        let Some(bindings) = aliases.get(entry) else {
            continue;
        };
        for &tablegen in decls {
            probe!();
            for &(runtime_binding, symbol) in bindings {
                probe!();
                if runtime_binding.slot == map.slot {
                    continue;
                }
                let mut origins = Vec::new();
                for &origin in operations.get(id).into_iter().flatten() {
                    probe!();
                    if origin.slot != runtime_binding.slot && origin.slot != map.slot {
                        origins.push(Some(origin));
                    }
                }
                if origins.is_empty() {
                    origins.push(None)
                }
                let destinations = targets.get(&(pin(runtime_binding), symbol));
                for generated_call in origins {
                    probe!();
                    let choices = destinations
                        .into_iter()
                        .flatten()
                        .copied()
                        .map(Some)
                        .chain(destinations.is_none().then_some(None));
                    for target in choices {
                        probe!();
                        if result.paths.len() >= budget.max_paths {
                            result.truncated = true;
                            return result;
                        }
                        result.paths.push(Candidate {
                            generated_call,
                            tablegen,
                            lowering: map,
                            runtime_binding,
                            target,
                        });
                    }
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<Site> {
        [
            (
                None,
                "lowering-intrinsic-map",
                "IR::IntrinsicKind::STORE -> llvm::Intrinsic::store_ref",
            ),
            (
                Some("backend"),
                "lowering-tablegen-declaration",
                "int_store_ref",
            ),
            (
                Some("backend"),
                "lowering-intrinsic-map",
                "Intrinsic::store_ref -> wrap",
            ),
            (Some("runtime"), "lowering-c-alias", "wrap -> store_impl"),
            (Some("runtime"), "external-symbol", "store_impl"),
            (Some("runtime"), "lowering-asm-set", "_wrap -> _store_impl"),
            (Some("other"), "external-symbol", "store_impl"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (mount, kind, name))| Site {
            tree: "tree".into(),
            slot: mount.map(str::to_owned),
            blob: format!("blob-{i}"),
            path: format!("unit-{i}"),
            line: 1,
            occurrence: 0,
            kind: kind.into(),
            name: name.into(),
            rule_text: None,
        })
        .collect()
    }
    #[test]
    fn requires_structured_mapping_and_same_pin() {
        let mut sites = sample();
        let result = retrieve(&sites, Budget::default());
        assert!(!result.truncated);
        assert_eq!(result.paths.len(), 1);
        assert_eq!(result.paths[0].generated_call, Some(&sites[0]));
        assert_eq!(result.paths[0].target, Some(&sites[4]));
        sites[4].tree = "old".into();
        assert_eq!(retrieve(&sites, Budget::default()).paths[0].target, None);
        sites[1].tree = "old".into();
        assert!(retrieve(&sites, Budget::default()).paths.is_empty());
    }
    #[test]
    fn alternatives_and_budget_exhaustion() {
        let mut sites = sample();
        sites[6].slot = Some("runtime".into());
        assert_eq!(retrieve(&sites, Budget::default()).paths.len(), 2);
        let limited = retrieve(
            &sites,
            Budget {
                max_paths: 1,
                ..Budget::default()
            },
        );
        assert!(limited.truncated);
        assert_eq!(limited.paths.len(), 1);
        let partial = retrieve(
            &sites,
            Budget {
                max_steps: 1,
                ..Budget::default()
            },
        );
        assert!(partial.truncated && partial.paths.is_empty());
    }
}
