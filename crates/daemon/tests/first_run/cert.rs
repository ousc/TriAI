//! Closed-world test authority for the two pinned, import-free files only.
//! SyntaxVerifier must authenticate the grammar observations before this
//! pass. A unique R09 result alone does not attest to missing declarations.
use super::*;
use triai_analysis::coverage::{Certificates, Evidence, Layer, Lookup};
use triai_core::package::{ObjectId, Row};

fn one<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let value = items.next()?;
    items.next().is_none().then_some(value)
}

fn resolve(p: &Package, k: &Key) -> Option<Nat> {
    one(p
        .dictionary
        .iter()
        .filter(|(_, kind, value)| kind == &k.0 && value == &k.1))
    .map(|entry| entry.0.clone())
}

fn row(name: &str, args: &[&Nat]) -> Row {
    (name.to_owned(), args.iter().map(|x| (*x).clone()).collect())
}

// Require a unique observation at the exact offsets; no evidence from
// neighbouring occurrences, alternative producers or another file.
fn check(p: &Package, r: &Row, object: &Nat, span: Range<usize>, producer: &str) -> Option<()> {
    p.rows.binary_search(r).ok()?;
    let (_, id, lo, hi, version) = one(p.sources.iter().filter(|s| &s.0 == r))?;
    (id == &ObjectId::Number(object.clone())
        && version == producer
        && *lo == Nat::from(span.start as u64)
        && *hi == Nat::from(span.end as u64))
    .then_some(())
}

fn inventory(p: &Package, target: &Nat) -> Option<String> {
    let valid = row("validTarget", &[target]);
    let (_, id, _, _, _) = one(p.sources.iter().filter(|s| s.0 == valid))?;
    let ObjectId::Number(manifest) = id else {
        return None;
    };
    let (_, raw) = one(p.objects.iter().filter(|(obj, _)| obj == id))?;
    if resolve(p, &key("manifest", &digest(raw)))? != *manifest {
        return None;
    }
    let record: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let publication: Publication =
        serde_json::from_value(record.get("publication")?.clone()).ok()?;
    let snapshot = Snapshot::restore(raw, &publication).ok()?;
    if publication.release != p.release
        || snapshot.inputs().dependencies.len() != 1
        || resolve(p, &key("target", &snapshot.fingerprint()))? != *target
    {
        return None;
    }

    let producer = identity_key(&["inventory", "1"]);
    let mut expected = BTreeSet::from([valid]);
    for (slot, path, body, tree) in [
        (None, "main.cj", APP, &snapshot.root().tree),
        (
            Some("api"),
            "api.ets",
            LIB,
            &snapshot.dependency("api")?.tree,
        ),
    ] {
        let unit = serde_json::to_string(&(slot, path.as_bytes())).ok()?;
        let tag = key("blob", &digest(body));
        let blob = resolve(p, &tag)?;
        let (_, original) = one(p
            .objects
            .iter()
            .filter(|(id, _)| id == &ObjectId::Number(blob.clone())))?;
        if original.as_slice() != body {
            return None;
        }
        let file = resolve(p, &("file".into(), identity_key(&[&unit, &tag.1])))?;
        let build = resolve(p, &key("unit", &unit))?;
        let path = resolve(p, &key("path", &unit))?;
        let tree = resolve(p, &key("tree", tree))?;
        expected.extend([
            row("targetUnit", &[target, &build]),
            row("memberOf", &[&build, &file]),
            row("buildPath", &[&build, &file, &path]),
            row("fileIn", &[&tree, &file, &path, &blob]),
        ]);
        check(
            p,
            &row("byteSize", &[&blob, &Nat::from(body.len() as u64)]),
            &blob,
            0..body.len(),
            &producer,
        )?;
    }
    for r in &expected {
        check(p, r, manifest, 0..raw.len(), &producer)?
    }
    for r in &p.rows {
        match r.0.as_str() {
            "byteSize" | "rangeAt" | "calleeName" | "tokenRole" | "enclosing" | "lexical"
            | "spelling" | "staticMethod" => {}
            _ if expected.contains(r) => {}
            // Imports, outer scopes and extra units are outside this authority.
            _ => return None,
        }
    }
    if p.rows.iter().filter(|r| r.0 == "byteSize").count() != 2 {
        return None;
    }
    Some(producer)
}

pub(super) fn certify(p: &Package, target: &Key, reference: &Key, bytes: &[u8]) -> Option<Fact> {
    let (slot, path) = if bytes == APP {
        (None, "main.cj")
    } else if bytes == LIB {
        (Some("api"), "api.ets")
    } else {
        return None;
    };
    let text = std::str::from_utf8(bytes).ok()?;
    let unit = serde_json::to_string(&(slot, path.as_bytes())).ok()?;
    let blob_key = key("blob", &digest(bytes));
    let blob = resolve(p, &blob_key)?;
    let file_key = ("file".to_string(), identity_key(&[&unit, &blob_key.1]));
    let file = resolve(p, &file_key)?;
    let lookup = Lookup {
        target: resolve(p, target)?,
        reference: resolve(p, reference)?,
    };
    let dependencies = inventory(p, &lookup.target)?;
    let syntax = one(p
        .sources
        .iter()
        .filter(|s| s.0.0 == "calleeName" && s.0.1.get(1) == Some(&lookup.reference)))?;
    let parser = &syntax.4;
    let [name, version]: [String; 2] = serde_json::from_str(parser).ok()?;
    if name != "triai-syntax" || version.is_empty() {
        return None;
    }
    let callee = text.find("lookup(id)")?;
    let span = callee..callee + "lookup".len();
    let call = callee..callee + "lookup(id)".len();
    let declaration = text.find("lookup")?;
    let decl_span = declaration..declaration + "lookup".len();
    let owner = text.find("resolve")?;
    if !(decl_span.end < owner && owner < callee) {
        return None;
    }
    let position = |range: Range<usize>, role: &str| {
        let lo = Nat::from(range.start as u64);
        let hi = Nat::from(range.end as u64);
        let anchor = identity_key(&["1", &lo.to_string(), &hi.to_string(), role, "0"]);
        let id = resolve(
            p,
            &(
                "occurrence".into(),
                identity_key(&[&unit, &blob_key.1, &anchor]),
            ),
        )?;
        check(
            p,
            &row("rangeAt", &[&id, &file, &lo, &hi]),
            &blob,
            range,
            parser,
        )?;
        Some(id)
    };
    let decl = position(decl_span.clone(), "decl")?;
    let caller = position(owner..owner + "resolve".len(), "decl")?;
    let site = position(call.clone(), "call")?;
    if position(span.clone(), "ref")? != lookup.reference {
        return None;
    }
    check(
        p,
        &row("tokenRole", &[&site, &3.into()]),
        &blob,
        call.clone(),
        parser,
    )?;
    check(
        p,
        &row("calleeName", &[&site, &lookup.reference]),
        &blob,
        span.clone(),
        parser,
    )?;
    let semantic = identity_key(&["flat-body", "1"]);
    let scope = resolve(
        p,
        &("scope".into(), identity_key(&[&target.1, &file_key.1])),
    )?;
    let spelling = resolve(p, &key("name", text.get(span.clone())?))?;
    let namespace = resolve(p, &key("namespace", "value"))?;
    let expected = [
        (row("enclosing", &[&site, &caller]), owner..call.end),
        (
            row("lexical", &[&lookup.reference, &scope, &1.into()]),
            span.clone(),
        ),
        (
            row("spelling", &[&lookup.reference, &spelling, &namespace]),
            span.clone(),
        ),
        (
            row("lexical", &[&decl, &scope, &0.into()]),
            decl_span.clone(),
        ),
        (
            row("spelling", &[&decl, &spelling, &namespace]),
            decl_span.clone(),
        ),
        (row("staticMethod", &[&decl]), decl_span),
    ];
    for (r, range) in &expected {
        check(p, r, &blob, range.clone(), &semantic)?
    }
    // Reject added declarations, aliases and competing callee observations
    // even when they do not change the current dispatch answer.
    for r in &p.rows {
        let fields = &r.1;
        let local = fields
            .first()
            .is_some_and(|x| [&decl, &caller, &site, &lookup.reference].contains(&x));
        let invalid = match r.0.as_str() {
            "rangeAt" => local != (fields.get(1) == Some(&file)),
            "tokenRole" => local && fields.as_slice() != [site.clone(), 3.into()],
            "calleeName" => {
                (local || fields.get(1) == Some(&lookup.reference))
                    && fields.as_slice() != [site.clone(), lookup.reference.clone()]
            }
            "lexical" | "spelling" | "staticMethod" | "enclosing" => {
                (local || fields.contains(&scope)) && !expected.iter().any(|(item, _)| item == r)
            }
            _ => false,
        };
        if invalid {
            return None;
        }
    }
    // Count by subject as well as by blob. A second range cannot be
    // smuggled into the other file while retaining the local source count.
    for anchor in [&site, &lookup.reference, &decl, &caller] {
        one(p
            .rows
            .iter()
            .filter(|(name, fields)| name == "rangeAt" && fields.first() == Some(anchor)))?;
    }
    for (table, count) in [("rangeAt", 4), ("tokenRole", 1), ("calleeName", 1)] {
        if p.sources
            .iter()
            .filter(|s| s.0.0 == table && s.1 == ObjectId::Number(blob.clone()))
            .count()
            != count
            || p.rows
                .iter()
                .filter(|r| {
                    r.0 == table
                        && r.1.first().is_some_and(|x| {
                            [&decl, &caller, &site, &lookup.reference].contains(&x)
                        })
                })
                .count()
                != count
        {
            return None;
        }
    }

    let reports = [
        (Layer::Syntax, parser),
        (Layer::Semantics, &semantic),
        (Layer::Dependencies, &dependencies),
    ];
    let input: [u8; 32] = Sha256::digest(
        serde_json::to_vec(&(
            target,
            reference,
            &blob_key,
            parser,
            &semantic,
            &dependencies,
        ))
        .ok()?,
    )
    .into();
    let mut checks = Certificates::default();
    checks.select(lookup.clone(), input);
    for (layer, producer) in reports {
        let observations: Vec<_> = p
            .sources
            .iter()
            .filter(|s| {
                &s.4 == producer
                    && (layer == Layer::Dependencies || s.1 == ObjectId::Number(blob.clone()))
            })
            .collect();
        if observations.is_empty() {
            return None;
        }
        let report_key = digest(&serde_json::to_vec(&(input, observations)).ok()?);
        if !checks.observe(Evidence {
            lookup: lookup.clone(),
            layer,
            input,
            producer_version: producer.clone(),
            report_key,
            complete: true,
        }) {
            return None;
        }
    }
    let ((table, ids), _) = checks.certificate(&lookup)?;
    if ids != [lookup.target, lookup.reference] {
        return None;
    }
    Some(fact(
        &table,
        vec![Id(target.clone()), Id(reference.clone())],
        span,
    ))
}

/// Run against each real parser result in the first-run scenario. Keep the
/// reference and name identical while withdrawing one layer at a time.
pub(super) fn check_rejections(p: &Package, target: &Key, reference: &Key, bytes: &[u8]) {
    let blob = ObjectId::Number(resolve(p, &key("blob", &digest(bytes))).unwrap());
    let ref_id = resolve(p, reference).unwrap();
    let deny =
        |candidate: &Package| assert!(certify(candidate, target, reference, bytes).is_none());
    for table in ["tokenRole", "staticMethod", "fileIn"] {
        let mut missing = p.clone();
        let removed = missing
            .sources
            .iter()
            .find(|s| {
                s.0.0 == table
                    && if table == "fileIn" {
                        s.0.1
                            .last()
                            .is_some_and(|id| ObjectId::Number(id.clone()) == blob)
                    } else {
                        s.1 == blob
                    }
            })
            .unwrap()
            .0
            .clone();
        missing.rows.retain(|r| *r != removed);
        missing.sources.retain(|s| s.0 != removed);
        deny(&missing);
    }
    let mut duplicate = p.clone();
    let mut extra = duplicate
        .sources
        .iter()
        .find(|s| s.0.0 == "rangeAt" && s.0.1[0] == ref_id)
        .unwrap()
        .clone();
    extra.1 = duplicate
        .sources
        .iter()
        .find(|s| s.0.0 == "rangeAt" && s.1 != blob)
        .unwrap()
        .1
        .clone();
    extra.0.1[2] = 0.into();
    extra.2 = 0.into();
    duplicate.rows.push(extra.0.clone());
    duplicate.sources.push(extra);
    duplicate.rows.sort();
    duplicate.sources.sort();
    deny(&duplicate);
    let mut stale = p.clone();
    let source = stale
        .sources
        .iter_mut()
        .find(|s| s.0.0 == "calleeName" && s.1 == blob)
        .unwrap();
    source.2 = 0.into();
    deny(&stale);
    let mut shadow = p.clone();
    let mut extra = shadow
        .sources
        .iter()
        .find(|s| s.0.0 == "lexical" && s.0.1[0] == ref_id)
        .unwrap()
        .clone();
    extra.0.1[2] = 0.into();
    shadow.rows.push(extra.0.clone());
    shadow.sources.push(extra);
    shadow.rows.sort();
    shadow.sources.sort();
    deny(&shadow);

    let mut broken = p.clone();
    let manifest = broken
        .sources
        .iter()
        .find(|s| s.0.0 == "validTarget")
        .unwrap()
        .1
        .clone();
    broken
        .objects
        .iter_mut()
        .find(|(id, _)| id == &manifest)
        .unwrap()
        .1[0] ^= 1;
    deny(&broken);
    let other = if bytes == APP { LIB } else { APP };
    assert!(certify(p, target, reference, other).is_none());
    assert!(certify(p, target, reference, &[bytes, b"\nimport extra\n"].concat()).is_none());
}
