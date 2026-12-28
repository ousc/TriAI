//! Per-owner reads before the package dictionary is allocated. A miss is an
//! ordinary subscription. Match both disappearing and newly provided names
//! using the same scope and guard rules as the archived R52 reader.
use super::{Address, Conditions, Pattern, Search};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footprint {
    pub reads: Vec<Search>,
    pub exports: BTreeSet<Address>,
}

fn valid(conditions: &Conditions) -> bool {
    conditions.iter().all(|(key, value)| !conditions.contains(&(key.clone(), !*value)))
}

impl Footprint {
    pub(crate) fn valid(&self) -> bool {
        self.reads.iter().all(|r| valid(&r.conditions))
            && self.exports.iter().all(|a| valid(&a.conditions))
    }
}

type List<'a> = Vec<(&'a str, &'a Search)>;

#[derive(Default)]
pub(crate) struct Subscribers<'a> {
    exact: BTreeMap<&'a [u8], List<'a>>,
    ranges: List<'a>,
}

impl<'a> Subscribers<'a> {
    pub(crate) fn new(previous: &'a BTreeMap<String, Footprint>) -> Self {
        let mut result = Self::default();
        for (unit, trace) in previous {
            for read in &trace.reads {
                let subscribers = match &read.pattern {
                    Pattern::Exact(name) => result.exact.entry(name.as_slice()).or_default(),
                    _ => &mut result.ranges,
                };
                subscribers.push((unit, read));
            }
        }
        result
    }

    pub(crate) fn invalidate<E>(
        &self,
        exports: &BTreeSet<Address>,
        pending: &mut BTreeSet<String>,
        mut charge: impl FnMut() -> Result<(), E>,
    ) -> Result<(), E> {
        for export in exports {
            charge()?;
            let exact = self.exact.get(export.name.as_slice()).into_iter().flatten();
            for &(owner, search) in exact.chain(&self.ranges) {
                charge()?;
                if !pending.contains(owner) && search.matches(export) {
                    pending.insert(owner.to_owned());
                }
            }
        }
        Ok(())
    }
}
