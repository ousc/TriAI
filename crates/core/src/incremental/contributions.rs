//! Differences of complete, validated source inventories. A source change
//! alone refreshes honey without dirtying membership.
use super::Patch;
use crate::package::{Package, Source};
use std::collections::BTreeSet;
#[derive(Debug)]
pub struct Contributions {
    pub withdrawn: Vec<Source>,
    pub added: Vec<Source>,
}
impl Contributions {
    pub(super) fn between(old: &Package, new: &Package) -> (Self, Patch) {
        let a: BTreeSet<_> = old.sources.iter().collect();
        let b: BTreeSet<_> = new.sources.iter().collect();
        let delta = Self {
            withdrawn: a.difference(&b).copied().cloned().collect(),
            added: b.difference(&a).copied().cloned().collect(),
        };
        // Packages have sorted unique rows. A row still backed by another
        // source remains in the successor even when its first origin vanishes.
        let remove = old
            .rows
            .iter()
            .filter(|r| new.rows.binary_search(r).is_err())
            .cloned()
            .collect();
        let insert = new
            .rows
            .iter()
            .filter(|r| old.rows.binary_search(r).is_err())
            .cloned()
            .collect();
        (
            delta,
            Patch {
                ids: new.ids.clone(),
                remove,
                insert,
            },
        )
    }
}
