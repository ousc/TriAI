//! Input manifests are complete for each producer, or unknown. Dropping an
//! input is itself a change, including an explicit change to an empty set.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Input {
    Source,
    Build,
    Dependency,
    Applicability,
    Run,
    Review,
    Producer,
}
pub type Manifest = BTreeMap<(Input, String), String>;

/// Compare both manifests, not just paths in the new checkout. Missing keys
/// in either version must invalidate their prior consumers.
pub fn affected(
    before: &BTreeMap<String, Option<Manifest>>,
    after: &BTreeMap<String, Option<Manifest>>,
) -> BTreeSet<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|k| match (before.get(*k), after.get(*k)) {
            (Some(Some(a)), Some(Some(b))) if !a.is_empty() && a == b => a
                .iter()
                .any(|((_, key), v)| key.trim().is_empty() || v.trim().is_empty()),
            _ => true,
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_dependency_and_missing_manifest_invalidates_its_producer() {
        use Input::*;
        for kind in [
            Source,
            Build,
            Dependency,
            Applicability,
            Run,
            Review,
            Producer,
        ] {
            let key = (kind, "item".into());
            let a = Manifest::from([(key.clone(), "one".into())]);
            let b = Manifest::from([(key, "two".into())]);
            let mut old = BTreeMap::from([
                ("one".into(), Some(a.clone())),
                ("keep".into(), Some(a)),
                ("unknown".into(), None),
            ]);
            let mut new = old.clone();
            new.insert("one".into(), Some(b));
            assert_eq!(
                affected(&old, &new),
                BTreeSet::from(["one".into(), "unknown".into()])
            );
            old.remove("one");
            assert!(affected(&old, &new).contains("one"));
            assert!(affected(&new, &old).contains("one"));
        }
    }
}
