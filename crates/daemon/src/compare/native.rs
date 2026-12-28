//! Compare two exact publications. The host binds the approved pair to one
//! change archive. Numeric IDs are local to that archive, never joined by value
//! across independently built packages.
use super::{Comparison, Difference, Error, Held, LocalInput, LocalOutput, Nat, Permission};
use crate::overview::native::Viewer;
mod anchors;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, time::Instant};
use triai_core::{
    interpreter::{EvalError, Evaluator},
    package::{EvidenceVerifier, Row},
    plan::Plan,
    session::Lease,
};
use triai_store::catalog::{self, Catalog};

/// Trusted coordinator input, never taken from Compare request parameters.
/// Both snapshots and the change are expressed in the right-hand package.
#[derive(Clone, PartialEq, Eq)]
pub struct Binding {
    pub releases: [String; 2],
    pub digests: [String; 2],
    pub snapshots: [Nat; 2],
    pub change: Nat,
}

pub struct Pages {
    binding: Binding,
    inner: Option<Comparison>,
    links: BTreeMap<String, String>,
}

fn evaluation(error: EvalError) -> Error {
    match error {
        EvalError::Budget => Error::Timeout,
        _ => Error::InvalidBase,
    }
}

// R50 on canonical packages. Package validation fixes weights to (1,1,1;2)
// and makes feature(declaration,part,_) functional. Two equal indexed parts
// therefore witness the threshold exactly, including ties across declarations.
// Charge the join before handing the remaining budget to the shared evaluator.
fn candidates(
    base: &[Row], binding: &Binding, budget: &mut usize, check: &impl Fn() -> Result<(), Error>,
) -> Result<Vec<Difference>, Error> {
    let [old, new] = &binding.snapshots;
    let mut parts = BTreeMap::new();
    let mut declarations = Vec::new();
    let mut weighted = false;
    let mut spend = || {
        *budget = budget.checked_sub(1).ok_or(Error::Timeout)?;
        if *budget % 1024 == 0 { check()?; }
        Ok::<_, Error>(())
    };
    for (name, args) in base {
        spend()?;
        match (name.as_str(), args.as_slice()) {
            ("weights", [c, a, b, d, threshold]) if c == &binding.change => {
                let one = Nat::from(1);
                if a != &one || b != &one || d != &one || *threshold != Nat::from(2) {
                    return Err(Error::InvalidBase);
                }
                weighted = true;
            }
            ("feature", [id, part, content]) => {
                let index = usize::try_from(&part.0).map_err(|_| Error::InvalidBase)?;
                let fields = parts.entry(id).or_insert([None; 3]);
                if fields.get_mut(index).ok_or(Error::InvalidBase)?.replace(content).is_some() {
                    return Err(Error::InvalidBase);
                }
            }
            ("declKind", [side, id, kind]) if side == old || side == new => {
                declarations.push((side, id, kind));
            }
            _ => {}
        }
    }
    if !weighted { return Ok(Vec::new()); }
    let mut index = BTreeMap::<_, Vec<&Nat>>::new();
    let mut matches = BTreeSet::new();
    for (building, side) in [(true, new), (false, old)] {
        for &(snapshot, id, kind) in &declarations {
            if snapshot != side { continue; }
            let Some(features) = parts.get(id) else { continue };
            for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                let (Some(left), Some(right)) = (features[a], features[b]) else { continue };
                let key = (kind, a, b, left, right);
                if building {
                    index.entry(key).or_default().push(id);
                } else if let Some(destinations) = index.get(&key) {
                    for &dest in destinations {
                        spend()?;
                        matches.insert((id, dest));
                    }
                }
            }
        }
    }
    Ok(matches.into_iter().map(|(a,b)| Difference::Candidate(a.clone(), b.clone())).collect())
}

fn project(
    query: &Evaluator<'_>, base: &[Row], binding: &Binding, rows: &mut Vec<Difference>,
    check: &impl Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    let [old, new] = &binding.snapshots;
    let change = &binding.change;
    // baseline and proposed both have a unique first column. Membership of
    // this exact pair therefore also proves there is no other R48 result.
    if !query.member("R48", &[change.clone(), old.clone(), new.clone()]).map_err(evaluation)? {
        return Err(Error::BadQuery);
    }
    check()?;
    let mut signed = BTreeSet::new();
    let mut clock = false;
    let mut envelope = false;
    let mut complete = false;
    let mut occurrence = false;
    let mut scope = false;
    for (name, args) in base {
        match (name.as_str(), args.as_slice()) {
            ("judgement", [_, before, left, after, right, sign]) if before == old && after == new => {
                signed.insert((left, right, sign));
            }
            ("asOf", [side, ..]) if side == new => clock = true,
            ("envelope", _) => envelope = true,
            ("completeOccurrenceMap", [id]) if id == change => complete = true,
            ("occurrenceKey", [side, _]) if side == old => occurrence = true,
            ("completeScope", [side, _]) if side == old => scope = true,
            _ => {}
        }
    }
    let mut confirmed = false;
    if clock && envelope {
        for (left, right, sign) in signed {
            let args = [change.clone(), left.clone(), right.clone(), sign.clone()];
            if !query.member("R49", &args).map_err(evaluation)? { continue; }
            if *sign > Nat::from(1) { return Err(Error::InvalidBase); }
            let yes = *sign == Nat::from(1);
            confirmed |= yes;
            rows.push(Difference::Judgement(left.clone(), right.clone(), yes));
        }
    }
    // R70 alone can hold without a positive R49. All six require an old
    // R11 binding, hence an old completeScope. Share R49 memoization.
    if scope && (confirmed || (complete && occurrence)) {
        check()?;
        let delta = query.evolution(change).map_err(evaluation)?;
        rows.extend(delta.lost_bindings.into_iter().map(Difference::LostBinding));
        rows.extend(delta.removed.into_iter().map(Difference::RemovedUse));
        rows.extend(delta.contract_impact.into_iter().map(|(a,b,u)| Difference::Compatibility(a,b,u)));
        rows.extend(delta.suggested.into_iter().map(|(u,b)| Difference::Advice(u,b)));
        rows.extend(delta.conflicts.into_iter().map(Difference::Conflict));
        rows.extend(delta.missing.into_iter().map(Difference::Unresolved));
    }
    Ok(())
}

// A use is a reference, not a call site. Resolve the reference within the
// right archive's baseline target and omit ambiguous dispatches entirely.
fn call_links(query: &Evaluator<'_>, base: &[Row],
    rows: &[super::Difference], workspace: &str, binding: &Binding,
    allowed: &BTreeSet<[String; 3]>) -> Result<BTreeMap<String, String>, Error> {
    use super::Difference::{LostBinding, RemovedUse, Compatibility};
    let usage = |row: &super::Difference| match row {
        LostBinding(u) | RemovedUse(u) | Compatibility(_, _, u) => Some(u.clone()),
        _ => None,
    };
    let mut links = BTreeMap::new();
    let target = binding.snapshots[0].to_string();
    if !allowed.iter().any(|args| args[0] == target)
        || !rows.iter().any(|r| usage(r).is_some()) {
        return Ok(links);
    }
    let mut references = BTreeMap::new();
    for (name, fields) in base {
        if let ("calleeName", [site, reference]) = (name.as_str(), fields.as_slice()) {
            references.entry(site).and_modify(|v| *v = None).or_insert(Some(reference));
        }
    }
    let mut unique = BTreeMap::new();
    let calls = match query.call_index(&binding.snapshots[0]) {
        Ok(calls) => calls,
        Err(EvalError::Budget) => return Ok(links),
        Err(_) => return Err(Error::InvalidBase),
    };
    for (site, methods) in calls.implementations {
        let Some(Some(reference)) = references.get(&site) else { continue };
        for implementation in methods {
            let call = [binding.snapshots[0].clone(), site.clone(), implementation];
            unique.entry(*reference).and_modify(|v| *v = None).or_insert(Some(call));
        }
    }
    for row in rows {
        let Some(id) = usage(row) else { continue };
        let Some(Some(call)) = unique.get(&id) else { continue };
        let args = [call[0].to_string(), call[1].to_string(), call[2].to_string()];
        if !allowed.contains(&args) { continue }
        let honey = crate::reader::wire::handle(workspace, &binding.releases[1], "R18", call)?;
        let key = row.encode();
        let mut value: serde_json::Value = serde_json::from_str(&key).map_err(|_| Error::Internal)?;
        value["call"] = serde_json::json!({"args":args,"honey_id":honey});
        links.insert(key, value.to_string());
    }
    Ok(links)
}

fn failure(error: catalog::Error) -> Error {
    match error {
        catalog::Error::NoRelease => Error::NoRelease,
        catalog::Error::Expired | catalog::Error::RulesChanged => Error::BadCursor,
        catalog::Error::ReplayMismatch => Error::ReplayMismatch,
        catalog::Error::Storage(_) => Error::Internal,
        catalog::Error::Package(_) => Error::BadPackage,
        _ => Error::Forbidden,
    }
}

fn authorize<V>(
    sides: [&Viewer<'_, V>; 2],
    workspace: &str,
    binding: &Binding,
) -> Result<(), Error> {
    for (i, side) in sides.into_iter().enumerate() {
        if workspace.trim().is_empty()
            || workspace != side.workspace
            || workspace != side.scope.workspace
            || !side.scope.permissions.contains(&Permission::Read)
            || side.approved.get(&binding.releases[i]) != Some(&binding.digests[i])
        {
            return Err(Error::Forbidden);
        }
        (side.authorize)()?;
    }
    if sides[0].rules != sides[1].rules {
        return Err(Error::BadProtocol);
    }
    Ok(())
}

fn recheck<V>(
    sides: [&Viewer<'_, V>; 2],
    workspace: &str,
    binding: &Binding,
    pins: [&Lease; 2],
) -> Result<(), Error> {
    authorize(sides, workspace, binding)?;
    let now = Instant::now();
    for (i, side) in sides.into_iter().enumerate() {
        let revision = pins[i].read(side.grant, now).map_err(super::map_error)?;
        if revision.id != binding.releases[i] || revision.rules != side.rules {
            return Err(Error::BadCursor);
        }
    }
    Ok(())
}

impl Pages {
    pub fn pin<V: EvidenceVerifier + Send + Sync>(
        sides: [&Viewer<'_, V>; 2],
        request: &LocalInput,
        binding: &Binding,
        expires: Instant,
        budget: usize,
    ) -> Result<Self, Error> {
        Self::pin_with_calls(sides, request, binding, expires, budget, None)
    }

    pub(crate) fn pin_with_calls<V: EvidenceVerifier + Send + Sync>(
        sides: [&Viewer<'_, V>; 2], request: &LocalInput, binding: &Binding,
        expires: Instant, budget: usize, allowed: Option<&BTreeSet<[String; 3]>>,
    ) -> Result<Self, Error> {
        let LocalInput::Compare { workspace, release, other_release, cursor } = request else {
            return Err(Error::BadQuery);
        };
        authorize(sides, workspace, binding)?;
        if cursor.is_some() {
            return Err(Error::BadCursor);
        }
        if release != &binding.releases[0] || other_release != &binding.releases[1] {
            return Err(Error::BadQuery);
        }
        let pin = |i: usize| {
            let side = sides[i];
            side.catalog
                .pin(side.grant, &binding.releases[i], side.rules, expires)
                .map_err(failure)
        };
        let leases = [pin(0)?, pin(1)?];
        let check = || {
            recheck(sides, workspace, binding, leases.each_ref().map(|p| p.session_lease()))
        };
        let read = |i: usize| {
            check()?;
            let side = sides[i];
            let package = side.catalog.read(side.grant, &leases[i]).map_err(failure)?;
            let mut hash = Sha256::new();
            serde_json::to_writer(&mut hash, &package).map_err(|_| Error::BadPackage)?;
            if package.release != binding.releases[i]
                || package.schema != side.rules
                || format!("{:x}", hash.finalize()) != binding.digests[i]
            {
                return Err(Error::Forbidden);
            }
            check()?;
            Ok(package)
        };
        // Validate the baseline before opening the potentially large archive.
        // The lease, not the materialized package, stays alive across pages.
        let baseline = read(0)?;
        // R04 summaries require both Read grants, never a source grant.
        let positions = anchors::baseline(&baseline, budget, &check)?;
        drop(baseline);
        let archive = read(1)?;
        let plan = Plan::embedded().map_err(|_| Error::Internal)?;
        let mut remaining = budget;
        let mut rows = candidates(&archive.rows, binding, &mut remaining, &check)?;
        check()?;
        let query = Evaluator::new(&plan, &archive.ids, &archive.rows, remaining)
            .map_err(evaluation)?;
        project(&query, &archive.rows, binding, &mut rows, &check)?;
        check()?;
        let mut links = match allowed {
            Some(grants) => call_links(&query, &archive.rows, &rows, workspace, binding, grants)?,
            None => BTreeMap::new(),
        };
        if !positions.is_empty() && rows.iter().any(|row| matches!(row, Difference::Judgement(_, _, true))) {
            links.extend(anchors::pairs(&positions, &archive, &rows, workspace, binding, budget, &check)?);
        }
        let inner = Comparison::from_rows(workspace, Held::Native(leases), rows);
        recheck(sides, workspace, binding, inner.leases.pair())?;
        Ok(Self { binding: binding.clone(), inner: Some(inner), links })
    }

    /// Supply the live host binding on every request. Dropping either approval
    /// terminates both pins and discards all remaining projected rows.
    pub fn page<V>(
        &mut self,
        sides: [&Viewer<'_, V>; 2],
        binding: &Binding,
        request: LocalInput,
        limit: usize,
    ) -> Result<LocalOutput, Error> {
        let mut inner = self.inner.take().ok_or(Error::BadCursor)?;
        if binding != &self.binding {
            return Err(Error::Forbidden);
        }
        recheck(sides, &inner.workspace, binding, inner.leases.pair())?;
        let mut page = inner.page(sides.map(|s| s.grant), &sides[0].scope, request, limit);
        if let Ok(LocalOutput::Compare { differences, .. }) = &mut page {
            for text in differences {
                if let Some(link) = self.links.remove(text) { *text = link; }
            }
        }
        recheck(sides, &inner.workspace, binding, inner.leases.pair())?;
        if !inner.done && !matches!(&page, Err(Error::Forbidden)) {
            self.inner = Some(inner);
        }
        page
    }
}
