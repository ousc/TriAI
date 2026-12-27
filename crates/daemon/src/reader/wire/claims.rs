//! R51 select. R43 is a visible, enabled statement of either sign.
//! R46 is the set of those signs, encoded as a two-bit state.
use super::{query, Error, Nat, Package};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn page(
    p: &Package, filter: Option<Nat>, after: Option<&[Nat]>, limit: usize, mut budget: usize,
) -> Result<query::Page, Error> {
    let known = |v: &Nat| p.ids.binary_search(v).is_ok();
    if limit == 0 || after.is_some_and(|a| a.len()!=3 ||
        filter.as_ref().map_or_else(|| !known(&a[0]), |v| v!=&a[0]) || !a[1..].iter().all(known)) {
        return Err(Error::BadQuery);
    }
    let mut charge = || {
        budget = budget.checked_sub(1).ok_or(Error::Timeout)?;
        Ok::<(), Error>(())
    };
    let mut old = BTreeSet::new();
    let mut new = BTreeMap::<_, Vec<_>>::new();
    let mut manifests = BTreeSet::new();
    let mut times = BTreeMap::<_, Vec<_>>::new();
    let mut envelopes = BTreeMap::<_, Vec<_>>::new();
    let mut scopes = BTreeMap::<_, Vec<_>>::new();
    let mut enabled = BTreeSet::new();
    let mut statements = Vec::new();
    let (zero, one) = (Nat::from(0), Nat::from(1));
    for (name, row) in &p.rows {
        charge()?;
        if !row.iter().all(known) { continue; }
        match (name.as_str(), row.as_slice()) {
            ("baseline", [c,s]) if filter.as_ref().is_none_or(|v| v==c) => {old.insert((c,s));}
            ("proposed", [c,s]) => new.entry(c).or_default().push(s),
            ("manifestAt", [s,_]) => {manifests.insert(s);}
            ("asOf", [s,v,k]) => times.entry(s).or_default().push((v,k)),
            ("envelope", [e,l,h,a,w]) => envelopes.entry(e).or_default().push((l,h,a,w)),
            ("scopeOf", [e,x]) => scopes.entry(e).or_default().push(x),
            ("enabledIn", [s,x]) => {enabled.insert((s,x));}
            ("statement", [e,c,b]) if b==&zero || b==&one => statements.push((e,c,b)),
            _ => {}
        }
    }
    let state = |s: &Nat, charge: &mut dyn FnMut() -> Result<(), Error>| {
        charge()?;
        let mut out = BTreeMap::new();
        let Some(clocks) = times.get(s) else { return Ok::<_, Error>(out) };
        for &(e,c,b) in &statements {
            charge()?;
            for &x in scopes.get(e).into_iter().flatten() {
                charge()?;
                if !enabled.contains(&(s,x)) {continue;}
                for &(v,k) in clocks {
                    charge()?;
                    for &(l,h,a,w) in envelopes.get(e).into_iter().flatten() {
                        charge()?;
                        if l<=v && v<h && a<=k && k<w {
                            *out.entry(c).or_insert(0u8) |= if b==&one {1} else {2};
                        }
                    }
                }
            }
        }
        Ok::<_, Error>(out)
    };
    // Request-local, with borrowed IDs. Each cached snapshot and every
    // contributing statement costs at least one unit of the same budget.
    // Cache hits still pay for comparisons, including rows outside this page.
    let mut states = BTreeMap::new();
    let mut keys = BTreeSet::new();
    let two = Nat::from(2);
    for (change,left) in old {
        if !manifests.contains(left) || after.is_some_and(|a| change < &a[0]) {continue;}
        for &right in new.get(change).into_iter().flatten() {
            charge()?;
            if left == right || !manifests.contains(right) {continue;}
            for snapshot in [left, right] {
                if let std::collections::btree_map::Entry::Vacant(slot) = states.entry(snapshot) {
                    slot.insert(state(snapshot, &mut charge)?);
                }
            }
            let before = &states[left];
            let current = &states[right];
            let added = current.keys().filter(|&&claim| !before.contains_key(claim));
            for &claim in before.keys().chain(added) {
                charge()?;
                let kind = match (before.get(claim),current.get(claim)) {
                    (Some(_),None) => &zero,
                    (None,Some(_)) => &one,
                    (Some(a),Some(b)) if a!=b && known(&Nat::from(u64::from(*a)))
                        && known(&Nat::from(u64::from(*b))) => &two,
                    _ => continue,
                };
                let key = [change, claim, kind];
                if !known(kind) || after.is_some_and(|a| key.iter().copied().cmp(a.iter()).is_le()) {continue;}
                keys.insert(key);
                if keys.len()>limit.saturating_add(1) {keys.pop_last();}
            }
        }
    }
    let more = keys.len()>limit;
    let rows: Vec<Vec<Nat>> = keys.into_iter().take(limit)
        .map(|key| key.into_iter().cloned().collect()).collect();
    let next = if more {rows.last().cloned()} else {None};
    Ok(query::Page {rows,next})
}
