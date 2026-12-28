use super::*;
use crate::{runtime::Kind, production::s07::Selection};
use triai_core::{interpreter::Evaluator, plan::Plan};

fn encode<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(value).map_err(|_| Error::Encoding)
}

fn store(objects: &mut BTreeMap<Id, Vec<u8>>, bytes: &[u8]) -> Id {
    let id = digest(bytes);
    objects.entry(id).or_insert_with(|| bytes.to_vec());
    id
}

fn event(key: &EventKey) -> String {
    format!("{}/{}/{}/{}", key.run, key.instance, key.attempt, key.sequence)
}

fn receipt(r: &Report, raw: Id) -> Result<Vec<u8>, Error> {
    let h = r.header();
    let kind = match &h.kind {
        Kind::Declaration => "declaration".to_owned(),
        Kind::Event(k) => event(k),
        Kind::Coverage => return Err(Error::Scope),
    };
    encode(&(raw, &h.producer, &h.version, &h.build, &h.deployment, kind, h.lo, h.hi))
}

fn crosswalk(
    req: &Request<'_, '_>, checked: &verify::Checked, missing: &mut BTreeSet<String>,
    materials: &mut BTreeMap<Id, Vec<u8>>,
) -> Result<Vec<Honey>, Error> {
    let mut evidence = Vec::new();
    let executions = &checked.executions;
    let Some(language) = &req.language else {
        if !executions.is_empty() { missing.insert("language coordinates".into()); }
        return Ok(evidence);
    };
    let base = language.package;
    if base.ids.binary_search(&language.target).is_err()
        || language.coordinates.keys().any(|key| !executions.contains_key(key)) {
        return Err(Error::Scope);
    }
    let plan = Plan::embedded().map_err(|_| Error::Query)?;
    let evaluator = Evaluator::new(&plan, &base.ids, &base.rows, 8_000_000).map_err(|_| Error::Query)?;
    let mut queries = Vec::new();
    for key in executions.keys() {
        let Some(coords) = language.coordinates.get(key) else {
            missing.insert(format!("coordinates/{}", event(key)));
            continue;
        };
        if coords.call[0] != language.target || coords.effects.iter().any(|p| p[0] != language.target) {
            return Err(Error::Scope);
        }
        let mut query = |relation: &str, args: &[Nat]| -> Result<(), Error> {
            if args.iter().any(|n| base.ids.binary_search(n).is_err()) { return Err(Error::Scope); }
            let present = evaluator.member(relation, args).map_err(|_| Error::Query)?;
            if !present { missing.insert(format!("{relation}/{}", event(key))); }
            queries.push((event(key), relation.to_owned(), args.to_vec(), present));
            Ok(())
        };
        query("R18", &coords.call)?;
        for effect in &coords.effects { query("R27", effect)?; }
        if coords.effects.is_empty() { missing.insert(format!("factory ports/{}", event(key))); }
    }
    evidence.push(report(store(materials, &encode(base)?), "language-package"));
    evidence.push(report(store(materials, &encode(&queries)?), "R18/R27"));
    Ok(evidence)
}

pub fn produce(
    registry: &Registry, history: &History, req: &Request<'_, '_>, host: &impl Host,
) -> Result<Stage, Error> {
    if registry.resolve(ID, req.environment).map_err(Error::Registry)? != &plugin() {
        return Err(Error::Scope);
    }
    let input = req.inputs;
    let ws = req.capture.snapshot();
    let manifest = ws.archive(req.publication).map_err(|_| Error::Scope)?;
    let tree = input.frozen;
    if tree.entry.mount != ws.inputs().root || tree.revision.as_ref() != Some(ws.root()) {
        return Err(Error::Scope);
    }
    if !tree.failures.is_empty() || !tree.entry.scope.contains(b"".as_slice()) {
        return Ok(Stage::Collect("repository inventory"));
    }
    let Some(cmake) = req.capture.source(None, input.cmake.as_bytes()) else {
        return Ok(Stage::Collect("build declaration"));
    };
    if !matches!(tree.files.get(input.cmake.as_bytes()),
        Some(crate::workspace::frozen::Item::File { bytes, .. }) if bytes.as_slice() == cmake)
    { return Err(Error::Scope); }
    if req.supplement.is_empty() { return Ok(Stage::Collect("generated registration supplement")); }
    let target = input.target;
    let archives: BTreeSet<Id> = target.callers.iter().chain(target.libraries.keys())
        .chain(target.libraries.values().flatten()).copied().collect();
    if target.callers.is_empty() || archives.iter().any(|a| !input.objects.contains_key(a)) {
        return Ok(Stage::Collect("selected IR and images"));
    }
    if !host.authorizes(req, &manifest) { return Err(Error::Scope); }
    let (native, checked) = native::plugins(input, |r| host.accepts(target.id, r)).map_err(Error::Native)?;
    let index = incremental::Index::project(input, &checked, req.summaries);
    let mut missing = BTreeSet::new();
    let gaps = host.gaps(req, &checked);
    if input.events.is_empty() { missing.insert("loader stream".into()); }
    for k in &checked.replay.pending { missing.insert(format!("unfinished load/{k}")); }
    for (k, reason) in &checked.unresolved {
        missing.insert(format!("witness/{}/{reason:?}", event(k)));
    }
    for gap in &native.unresolved { missing.insert(format!("native/{gap:?}")); }
    for opening in &checked.discovery.openings {
        match opening.selection {
            Selection::Undeclared | Selection::Conditional => {
                missing.insert(format!("activation/{}", opening.site.bytes.start));
            }
            _ => {}
        }
    }
    if !checked.discovery.unresolved.is_empty() && !gaps.contains(&agent::Gap::CustomScan) {
        missing.insert("unresolved loader sites".into());
    }
    for k in checked.replay.extensions.attempts.keys() {
        if !req.summaries.reads.contains_key(k) { missing.insert(format!("read set/{}", event(k))); }
    }
    for (job, group) in index.groups() {
        if group.outputs.values().any(Option::is_none) { missing.insert(format!("output/{job:?}")); }
    }
    let mut materials = BTreeMap::new();
    let mut language = crosswalk(req, &checked, &mut missing, &mut materials)?;
    let manifest_id = store(&mut materials, &manifest);
    let cmake_id = store(&mut materials, cmake);
    let supplement = store(&mut materials, req.supplement);
    let mut discovery = vec![
        report(manifest_id, "snapshot"),
        Honey::Source { revision: ws.root().commit.clone(), object: cmake_id, start: 0, end: cmake.len() as u64 },
    ];
    for id in &archives {
        let bytes = &input.objects[id];
        if digest(bytes) != *id { return Err(Error::Scope); }
        materials.insert(*id, bytes.clone());
        discovery.push(report(*id, "compiler/linker"));
    }
    let mut registration = vec![Honey::Generated { archive: supplement, scope: "S03".into() }];
    let mut receipts = Vec::new();
    let mut hashes = BTreeMap::new();
    for r in input.events.iter().chain(input.declarations) {
        let bytes = r.raw();
        let raw = *hashes.entry((bytes.as_ptr(), bytes.len())).or_insert_with(|| store(&mut materials, bytes));
        let header = store(&mut materials, &receipt(r, raw)?);
        receipts.push(header);
        registration.push(report(header, "recorder-header"));
        match &r.header().kind {
            Kind::Event(k) => registration.push(Honey::Runtime {
                archive: raw, scope: format!("{}..{}", r.header().lo, r.header().hi),
                run: k.run.to_string(), event: event(k),
            }),
            _ => registration.push(report(raw, "mapping")),
        }
    }
    let images: Vec<_> = input.layout.images.iter().map(|(path, i)|
        (path, &i.cmake_target, i.library, i.enabled)).collect();
    let libs: Vec<_> = target.libraries.iter().collect();
    let reads: Vec<_> = req.summaries.reads.iter().map(|(k, ports)| (event(k), ports)).collect();
    let values: Vec<_> = req.summaries.values.iter().collect();
    let summary = store(&mut materials, &encode(&(reads, values, &missing, &gaps))?);
    language.push(report(summary, "summary/coverage"));
    let contract = encode(&(
        "s07/input/1", manifest_id, (input.cmake, cmake_id, input.flags),
        (target.id, &target.triple, &target.callers, libs),
        (&input.layout.directories, images), (input.generated.package.fingerprint, supplement),
        receipts, summary, materials.keys().collect::<Vec<_>>(),
        (&req.environment.language, &req.environment.conditions, &req.environment.capabilities),
    ))?;
    let id = store(&mut materials, &contract);
    let claim = |predicate: &str, arguments: Vec<String>| Claim {
        input: id, target: target.triple.clone(), context: ws.fingerprint(),
        proposition: Proposition::Observation, predicate: predicate.into(), arguments,
        conditions: input.flags.iter().map(|(key, v)| Condition {
            key: key.clone(), value: v.to_string(),
        }).collect(),
    };
    let token = format!("{:x}", Sha256::digest(&contract));
    let mut seeds = Vec::new();
    for (name, honey) in INPUTS.iter().zip([discovery, registration, language]) {
        seeds.push(observed(claim(name, vec![token.clone()]), "read", vec![], honey)?);
    }
    let joint = observed(claim(JOINT, vec![token]), "join", seeds.iter().map(Observation::id).collect(),
        vec![report(id, "contract")])?;
    let dictionary = history.allocate(native.keys()).map_err(Error::Package)?;
    let identities = dictionary.iter().map(|(n, role, path)| ((role.clone(), path.clone()), n.clone())).collect();
    let rows = native.rows(&identities).map_err(Error::Native)?;
    let mut roots = Vec::new();
    for (row, record) in rows.iter().zip(&native.records) {
        if !TABLES.contains(&record.table) { return Err(Error::Scope); }
        let mut honey = vec![report(id, "contract")];
        for origin in &record.origins {
            match origin {
                native::Origin::Object(object, span) => {
                    if span.is_empty() || materials.get(object).and_then(|v| v.get(span.clone())).is_none() {
                        return Err(Error::Scope);
                    }
                    honey.push(report(*object, &format!("{}..{}", span.start, span.end)));
                }
                native::Origin::Report(r) => {
                    let raw = hashes[&(r.raw().as_ptr(), r.raw().len())];
                    honey.push(report(raw, &format!("{}..{}", r.header().lo, r.header().hi)));
                    honey.push(report(digest(&receipt(r, raw)?), "header"));
                }
            }
        }
        let root = observed(claim(record.table, row.1.iter().map(ToString::to_string).collect()),
            "project", vec![joint.id()], honey)?;
        roots.push((row.clone(), root));
    }
    let ids = (0..=4).map(Nat::from).chain(dictionary.iter().map(|(n, _, _)| n.clone()))
        .collect::<BTreeSet<_>>().into_iter().collect();
    let package = Package {
        schema: "triai/1".into(), release: req.publication.release.clone(),
        parent: history.head().map(str::to_owned), ids, dictionary,
        rows: rows.into_iter().collect::<BTreeSet<_>>().into_iter().collect(),
        objects: vec![], sources: vec![], approvals: vec![],
    };
    Ok(Stage::Ready(Box::new(Draft {
        environment: req.environment.clone(), checked, index, package, seeds, joint, roots,
        materials, missing, gaps,
    })))
}
