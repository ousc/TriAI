use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use super::{Error, EvidenceVerifier, Nat, ObjectId, Package, Row};

/// Mirrors TriAI.System.keyed.
pub const KEYED: [&str; 12] = [
    "inDeployment",
    "descriptor",
    "callArity",
    "formalArity",
    "asOf",
    "releaseNo",
    "manifestAt",
    "treeOf",
    "byteSize",
    "baseline",
    "proposed",
    "exitOf",
];

static ARITIES: LazyLock<BTreeMap<&str, usize>> = LazyLock::new(|| {
    crate::SIGNATURES
        .lines()
        .map(|s| {
            let (name, args) = s.split_once('(').expect("embedded predicate");
            (name, args.split(',').count())
        })
        .collect()
});

/// Checks the Lean System.valid projection. It does not require production
/// ordering, archived bytes or identity records, so Lean fixtures can use it.
pub fn validate_base(ids: &[Nat], rows: &[Row]) -> Result<(), Error> {
    let domain: BTreeSet<_> = ids.iter().collect();
    if !domain.contains(&Nat::from(0)) || !domain.contains(&Nat::from(1)) {
        return Err(Error::InvalidBase);
    }
    let mut keyed = BTreeMap::new();
    let mut tasks = BTreeMap::new();
    let two = domain.contains(&Nat::from(2));
    let three = domain.contains(&Nat::from(3));
    for (table, args) in rows {
        let name = table.as_str();
        if ARITIES.get(name) != Some(&args.len()) || args.iter().any(|v| !domain.contains(v)) {
            return Err(Error::InvalidBase);
        }
        if KEYED.contains(&name)
            && keyed
                .insert((name, &args[0]), &args[1..])
                .is_some_and(|old| old != &args[1..])
        {
            return Err(Error::InvalidBase);
        }
        let bit = match name {
            "pending" => 1u8,
            "finished" => 2,
            "failedTask" if two => 4,
            _ => continue,
        };
        *tasks.entry(args).or_insert(0u8) |= bit;
    }
    for (key, flags) in tasks {
        if flags.count_ones() < 2 {
            continue;
        }
        // R77 quantifies over the active domain. In tiny Lean fixtures
        // finished-with-results (state 3) may be outside this domain.
        if !three && flags & 2 != 0 && flags & 5 != 5 {
            let items = rows
                .iter()
                .filter(|(name, a)| name == "candidateItem" && a[0] == key[1])
                .map(|(_, a)| &a[1])
                .collect::<BTreeSet<_>>();
            if rows
                .iter()
                .any(|(name, a)| name == "published" && a[0] == key[0] && items.contains(&a[1]))
            {
                continue;
            }
        }
        return Err(Error::InvalidBase);
    }
    Ok(())
}

// Zero-based scalar columns: indices, counts, timestamps, literals and
// enumeration codes occupy the same numeric domain as identities.
fn scalar(name: &str, col: usize) -> bool {
    match name {
        "asOf" | "docRange" | "envelope" | "weights" => col > 0,
        "readRegion" | "writeRegion" => (2..=4).contains(&col),
        "rangeAt" => col >= 2,
        "eventRow" => col == 2 || col == 4,
        "annotates" | "contractRow" | "declKind" | "gateValue" | "lexical" | "protocolTag"
        | "regionOwner" | "typeParameter" => col == 2,
        "childAt" | "expects" | "feature" | "fieldSlot" | "formalAt" | "instanceArg"
        | "operand" | "parameterType" | "parentAt" | "probe" | "scopeLink" | "syntaxChild"
        | "tokenRole" | "byteSize" | "callArity" | "formalArity" | "releaseNo" => col == 1,
        "judgement" | "verification" => col == 5,
        "mappingRecord" => col == 3,
        "observation" => col >= 3,
        "migrationAdvice" | "reasonStatement" => col == 4,
        "statement" | "parentInput" | "expectsEffect" => col == 2,
        "fallsThrough" | "pureRole" => true,
        _ => false,
    }
}

pub(super) fn structure(p: &Package) -> Result<(), Error> {
    if !p.ids.windows(2).all(|a| a[0] < a[1]) || !p.rows.windows(2).all(|a| a[0] < a[1]) {
        return Err(Error::BadPackage);
    }
    // R21 uses role 4 in addition to the state codes 0..3.
    if (2..=4).any(|v| p.ids.binary_search(&Nat::from(v)).is_err()) {
        return Err(Error::BadPackage);
    }
    let dict: BTreeSet<_> = p.dictionary.iter().map(|(id, _, _)| id).collect();
    if dict.iter().any(|id| p.ids.binary_search(id).is_err()) {
        return Err(Error::BadPackage);
    }
    // Membership requires a common task for both inputs, including pending items.
    let mut tasks = BTreeMap::<_, BTreeSet<_>>::new();
    let mut inputs = BTreeSet::new();
    for (table, args) in &p.rows {
        match (table.as_str(), args.as_slice()) {
            ("candidateItem", [task, item, claim]) => {
                tasks.entry((item, claim)).or_default().insert(task);
            }
            ("taskInput", [task, frag]) => {
                inputs.insert((task, frag));
            }
            _ => {}
        }
    }
    let mut states = BTreeMap::new();
    let mut weights = BTreeSet::new();
    let mut changes = BTreeSet::new();
    let mut features = BTreeSet::new();
    let max_time = Nat::from(u64::MAX);
    for (table, args) in &p.rows {
        let name = table.as_str();
        // Delegate arity, unknown tables and out-of-domain values to System.valid.
        if ARITIES.get(name) != Some(&args.len()) {
            continue;
        }
        if args
            .iter()
            .enumerate()
            .any(|(i, x)| !scalar(name, i) && !dict.contains(x) && p.ids.binary_search(x).is_ok())
        {
            return Err(Error::BadPackage);
        }
        let invalid = match name {
            "candidateAt" => !tasks
                .get(&(&args[3], &args[2]))
                .is_some_and(|set| set.iter().any(|task| inputs.contains(&(*task, &args[1])))),
            "published" | "rejected" => states.insert(args, name).is_some_and(|prev| prev != name),
            "weights" => {
                !weights.insert(&args[0])
                    || args[1..]
                        .iter()
                        .zip([1, 1, 1, 2])
                        .any(|(x, n)| *x != Nat::from(n))
            }
            "baseline" | "proposed" => {
                changes.insert(&args[0]);
                false
            }
            "feature" => args[1] > Nat::from(2) || !features.insert(&args[..2]),
            "asOf" => args[1] >= max_time || args[2] >= max_time,
            "envelope" => {
                args[1] >= max_time
                    || args[3] >= max_time
                    || args[2] > max_time
                    || args[4] > max_time
                    || args[1] > args[2]
                    || args[3] > args[4]
            }
            _ => false,
        };
        if invalid {
            return Err(Error::BadPackage);
        }
    }
    if !changes.is_subset(&weights) {
        return Err(Error::BadPackage);
    }
    Ok(())
}

pub(super) fn sources(p: &Package, verifier: Option<&dyn EvidenceVerifier>) -> Result<(), Error> {
    let mut objects = BTreeMap::new();
    for (id, bytes) in &p.objects {
        if objects
            .insert(id, bytes.as_slice())
            .is_some_and(|prev| prev != bytes)
        {
            return Err(Error::BadSource);
        }
    }
    let object = |id: &ObjectId| objects.get(id).copied().ok_or(Error::BadSource);
    let attested = verifier.and_then(|v| v.attest_sources(p));
    if attested == Some(false) {
        return Err(Error::BadSource);
    }
    let mut covered = BTreeSet::new();
    for src @ (row, id, lo, hi, producer) in &p.sources {
        if p.rows.binary_search(row).is_err() || producer.trim().is_empty() {
            return Err(Error::BadSource);
        }
        let offset = |n: &Nat| usize::try_from(&n.0).map_err(|_| Error::BadSource);
        let excerpt = object(id)?
            .get(offset(lo)?..offset(hi)?)
            .ok_or(Error::BadSource)?;
        if attested.is_none() && verifier.is_some_and(|v| !v.source(p, src, excerpt)) {
            return Err(Error::BadSource);
        }
        covered.insert(row);
    }
    if covered.len() != p.rows.len() {
        return Err(Error::BadSource);
    }
    for (name, args) in &p.rows {
        match (name.as_str(), args.as_slice()) {
            ("byteSize", [id, n]) => {
                if object(&ObjectId::Number(id.clone()))?.len()
                    != usize::try_from(&n.0).map_err(|_| Error::BadSource)?
                {
                    return Err(Error::BadSource);
                }
            }
            ("fileIn", [_, _, _, id]) => {
                object(&ObjectId::Number(id.clone()))?;
            }
            _ => {}
        }
    }
    for approval @ (task, input, response, decision) in &p.approvals {
        let (i, r, d) = (object(input)?, object(response)?, object(decision)?);
        if !p.dictionary.iter().any(|(id, _, _)| id == task)
            || d.is_empty()
            || response == decision
            || verifier.is_some_and(|v| !v.approval(p, approval, i, r, d))
        {
            return Err(Error::BadSource);
        }
    }
    Ok(())
}
