//! Host-only excerpts. Neither a text-search match nor a public
//! honey handle grants byte access. The public socket has no such operation.
use super::{BUDGET, BTreeSet, DEADLINE, Error, Grant, Instant, Nat, Package, Policy, RULES, Service, catalog, failure, wire};
use triai_core::{
    package::identity_key,
    session::Revision,
    workspace::{Selection, Snapshot, Target, snapshot::Publication},
};
use triai_store::honey::{
    call_source::{self, Error as SourceError, Excerpt},
    position_source as store_position,
};

// The trusted launcher pins typed object identity and two half-open ranges.
// None of these bounds, the kind, or the origin row come from a read request.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArchiveGrant {
    pub relation: String,
    pub args: Vec<String>,
    pub honey_id: String,
    object: String,
    revision: String,
    start: String,
    end: String,
    from: String,
    to: String,
}

enum Origin<'a> { Code(&'a Nat,&'a Nat), Fragment(&'a Nat), Write(&'a Nat, &'a Nat) }

impl ArchiveGrant {
    fn origin<'a>(&self, args: &'a [Nat]) -> Result<Origin<'a>, Error> {
        match (self.relation.as_str(), args) {
            ("R04", [file,pos]) => Ok(Origin::Code(file,pos)),
            ("R36", [frag, _]) | ("R38", [frag, _, _])
            | ("R56" | "R57" | "R64", [_, frag, _])
            | ("R60" | "R61", [_, frag, _, _])
            | ("R62", [_, _, _, _, _, frag]) | ("R80", [_, _, _, _, _, frag, _]) =>
                Ok(Origin::Fragment(frag)),
            ("R81" | "R82", [run, _, write, _]) => Ok(Origin::Write(run, write)),
            _ => Err(Error::Forbidden),
        }
    }

    fn bounds(&self) -> Result<[usize; 4], Error> {
        let index = |raw: &str| raw.parse::<usize>().ok().filter(|n| n.to_string() == raw)
            .ok_or(Error::Forbidden);
        let from = index(&self.from)?;
        let start = index(&self.start)?;
        let end = index(&self.end)?;
        let to = index(&self.to)?;
        if from > start || start >= end || end > to || to - from > 65536 {
            return Err(Error::Forbidden);
        }
        Ok([from, start, end, to])
    }

    pub(super) fn validate(&self, workspace: &str, release: &str) -> Result<Vec<Nat>, Error> {
        if self.args.len() > 7 || !(3..=512).contains(&self.object.len())
            || self.object.chars().any(char::is_control)
            || !(self.object.starts_with("s:") || self.object.starts_with("n:"))
        { return Err(Error::Forbidden); }
        let parse = |s: &str| -> Result<Nat, Error> {
            if !(1..=128).contains(&s.len()) || (s.starts_with('0') && s.len()>1)
                || !s.bytes().all(|b| b.is_ascii_digit()) { return Err(Error::Forbidden); }
            serde_json::from_str(s).map_err(|_| Error::Forbidden)
        };
        if let Some(n) = self.object.strip_prefix("n:") { parse(n)?; }
        parse(&self.revision)?;
        self.bounds()?;
        let args = self.args.iter().map(|s| parse(s)).collect::<Result<Vec<_>, _>>()?;
        self.origin(&args)?;
        if wire::handle(workspace,release,&self.relation,&args)? != self.honey_id {
            return Err(Error::Forbidden);
        }
        Ok(args)
    }
}

pub(super) struct Window {
    pub kind: &'static str,
    pub location: String,
    pub object: String,
    pub revision: String,
    pub start: usize,
    pub end: usize,
    pub size: usize,
    pub more: bool,
    pub excerpt: Excerpt,
}

fn unique<T>(mut values: impl Iterator<Item=T>) -> Result<T,Error> {
    let first = values.next().ok_or(Error::BadSource)?;
    if values.next().is_some() { return Err(Error::BadSource); }
    Ok(first)
}

impl Service<Policy> {
    pub(super) fn archive_window(&self, release: &str, entry: &ArchiveGrant, pages: u8)
        -> Result<Window, Error>
    {
        use triai_core::{honey, package::ObjectId};
        if pages > 64 || !self.policy.approved.contains_key(release) { return Err(Error::Forbidden); }
        let args = entry.validate(&self.policy.workspace,release)?;
        let [from,start,end,to] = entry.bounds()?;
        let grant = self.catalog.connect("desktop-archive-window".into()).map_err(failure)?;
        let result = (|| {
            self.authorize(&grant)?;
            let snapshot = self.catalog.snapshot(&grant,release,RULES,Instant::now()+DEADLINE)
                .map_err(archive_error)?;
            let check = || {
                self.authorize(&grant)?;
                let rev = snapshot.lease().revision(&grant).map_err(failure)?;
                if rev.id != release || rev.rules != RULES { return Err(Error::Forbidden); }
                Ok(())
            };
            check()?;
            let package = snapshot.package(&grant).map_err(archive_error)?;
            if package.release != release || package.schema != RULES || !self.policy.allows(package)
                || args.iter().any(|id| package.ids.binary_search(id).is_err())
            { return Err(Error::Forbidden); }
            let proof = honey::explain(package,&entry.relation,&args,BUDGET).map_err(|_|Error::BadSource)?;
            let projection = proof.projection();
            if !projection.member { return Err(Error::Forbidden); }
            check()?;
            // The projection includes whole input tables. Select only a
            // mandatory witness at the bound endpoint, never an arbitrary row.
            let (kind,location,fact) = match entry.origin(&args)? {
                Origin::Code(file,pos) => {
                    let exact = store_position::read(&snapshot,&grant,&[file.clone(),pos.clone()],BUDGET)
                        .map_err(source_error)?;
                    if (exact.start,exact.end)!=(start,end) {return Err(Error::Forbidden);}
                    let fact = unique(projection.rows.iter().filter(|(table,fields)|
                        table=="rangeAt" && fields.first()==Some(pos)))?;
                    let binding = unique(projection.rows.iter().filter(|(table,fields)|
                        table=="fileIn" && fields.get(1)==Some(file)))?;
                    let [tree,_,_,_] = binding.1.as_slice() else {return Err(Error::BadSource)};
                    let rev: Nat = serde_json::from_str(&entry.revision).map_err(|_|Error::Forbidden)?;
                    let lookup = unique(package.rows.iter().filter(|(table,fields)|
                        table=="treeOf" && fields.first()==Some(&rev)))?;
                    if lookup.1.get(1)!=Some(tree) {return Err(Error::Forbidden);}
                    ("code",format!("文件 {file} · 位置 {pos}"),fact)
                }
                Origin::Fragment(frag) => {
                    let fact = unique(projection.rows.iter().filter(|(table,fields)|
                        table=="rangeAtDoc" && fields.first()==Some(frag)))?;
                    let [_,doc] = fact.1.as_slice() else { return Err(Error::BadSource) };
                    if doc.to_string()!=entry.revision { return Err(Error::Forbidden); }
                    ("document",format!("片段 {frag}"),fact)
                }
                Origin::Write(run,write) => {
                    let fact = unique(projection.rows.iter().filter(|(table,fields)|
                        table=="eventRow" && fields.first()==Some(run) && fields.get(1)==Some(write)))?;
                    let [_,_,_,_,stage] = fact.1.as_slice() else { return Err(Error::BadSource) };
                    if *stage!=Nat::from(2) || run.to_string()!=entry.revision { return Err(Error::Forbidden); }
                    ("runtime",format!("写入事件 {write}"),fact)
                }
            };
            let found = unique(honey::source::locate(package,release,fact)
                .map_err(|_|Error::BadSource)?.into_iter())?;
            let source = found.source;
            let object = match &source.1 {
                ObjectId::Name(name)=>format!("s:{name}"),
                ObjectId::Number(id)=>format!("n:{id}"),
            };
            if object!=entry.object || found.range!=(start..end) { return Err(Error::Forbidden); }
            let sources = snapshot.sources(&grant).map_err(archive_error)?;
            let origin = unique(sources.origins(fact))?;
            let stored = snapshot.objects(&grant).map_err(archive_error)?.get(&source.1).ok_or(Error::BadSource)?;
            if projection.sources.binary_search(source).is_err() || origin.object!=source.1
                || origin.lo!=source.2 || origin.hi!=source.3 || origin.producer!=source.4
                || stored.size!=found.original.len() as u64
            { return Err(Error::BadSource); }
            let region = std::str::from_utf8(found.original.get(from..to).ok_or(Error::BadSource)?)
                .map_err(|_|Error::BadSource)?;
            if !region.is_char_boundary(start-from) || !region.is_char_boundary(end-from) {
                return Err(Error::BadSource);
            }
            let radius = usize::from(pages)*1024;
            let mut lo = start.saturating_sub(radius).max(from);
            let mut hi = end.saturating_add(radius).min(to);
            while !region.is_char_boundary(lo-from) { lo+=1; }
            while !region.is_char_boundary(hi-from) { hi-=1; }
            let bytes = found.original[lo..hi].to_vec();
            check()?;
            Ok(Window {kind,location,object,revision:entry.revision.clone(),start,end,
                size:found.original.len(),more:lo>from || hi<to,excerpt:Excerpt{start:lo,end:hi,bytes}})
        })();
        self.catalog.revoke(&grant).map_err(failure)?;
        result
    }
}

fn archive_error(error: catalog::Error) -> Error {
    match error {
        catalog::Error::Storage(_) | catalog::Error::Package(triai_core::package::Error::BadSource) => Error::BadSource,
        other => failure(other),
    }
}

fn source_error(error: SourceError) -> Error {
    match error {
        SourceError::Forbidden => Error::Forbidden,
        SourceError::Expired => Error::BadCursor,
        SourceError::BadSource => Error::BadSource,
        SourceError::Mismatch => Error::ReplayMismatch,
        SourceError::Budget => Error::Timeout,
    }
}

fn permitted<const N: usize>(args: [&str; N], approved: &BTreeSet<[String; N]>) -> Result<(), Error> {
    // Match one entire ordered entry, never independent allowlists.
    if !args.iter().all(|v| (1..=128).contains(&v.len())
        && (v.len() == 1 || !v.starts_with('0')) && v.bytes().all(|b| b.is_ascii_digit()))
        || !approved.contains(&args.map(str::to_owned))
    {
        return Err(Error::Forbidden);
    }
    Ok(())
}

fn subject<const N: usize>(
    workspace: &str,
    release: &str,
    raw: [&str; N],
    domain: &[Nat],
    honey_id: &str,
) -> Result<[Nat; N], Error> {
    // Compare canonical decimal spellings against the pinned active domain.
    // Never parse arbitrary-sized caller input or narrow IDs to machine words.
    let relation = match N {
        2 => "R04",
        3 => "R18",
        _ => return Err(Error::Forbidden),
    };
    let mut args = std::array::from_fn(|_| Nat::default());
    for (arg, value) in args.iter_mut().zip(raw) {
        *arg = domain.iter().find(|id| id.to_string() == value).cloned().ok_or(Error::BadQuery)?;
    }
    if wire::handle(workspace, release, relation, &args)? != honey_id {
        return Err(Error::ReplayMismatch);
    }
    Ok(args)
}

// The private call pipe belongs only to an initial api-slot publication.
// Match the inventory manifest against the native lease, without touching Git.
fn api_slot(package: &Package, revision: &Revision, workspace: &str, target: &Nat) -> Result<(), Error> {
    let mut anchors = package.sources.iter().filter(|s| s.0.0 == "validTarget");
    let ((_, fields), object, lo, hi, producer) = anchors.next().ok_or(Error::Forbidden)?;
    let (_, bytes) = package.objects.iter().find(|(id, _)| id == object).ok_or(Error::BadSource)?;
    if anchors.next().is_some()
        || *producer != identity_key(&["inventory", "1"])
        || *lo != Nat::from(0) || *hi != Nat::from(bytes.len() as u64)
        || package.parent.is_some() || revision.target.generation != 1
    { return Err(Error::Forbidden); }
    let publication = Publication {
        release: revision.id.clone(),
        target: Target { generation: 1, fingerprint: revision.target.fingerprint.clone() },
        review_manifest: "empty/1".into(),
        runs: BTreeSet::new(),
    };
    let fixed = Snapshot::restore(bytes, &publication).map_err(|_| Error::Forbidden)?;
    let inputs = fixed.inputs();
    let dep = inputs.dependencies.get("api").ok_or(Error::Forbidden)?;
    let [_, grammar]: [String; 2] =
        serde_json::from_slice(&inputs.configuration).map_err(|_| Error::Forbidden)?;
    if inputs.workspace != workspace || inputs.producer != "triai-syntax"
        || inputs.dependencies.len() != 1 || inputs.root.repository == dep.repository
        || inputs.coverage.as_slice() != b"tracked-languages/1"
        || !fixed.root().changes.is_empty()
        || fixed.dependency("api").is_none_or(|rev| !rev.changes.is_empty())
        || !matches!(&inputs.root.selection, Selection::Commit(_))
        || !matches!(&dep.selection, Selection::Commit(_))
        || grammar.len() != 64 || !grammar.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || inputs.configuration != identity_key(&["api-slot/1", &grammar]).as_bytes()
    { return Err(Error::Forbidden); }
    if fields.as_slice() != std::slice::from_ref(target) { return Err(Error::ReplayMismatch); }
    Ok(())
}

// The approved site maps to the call's name token, not to the enclosing
// expression, import spelling or definition in the dependency.
fn name_position(package: &Package, site: &Nat) -> Result<[Nat; 2], Error> {
    let mut names = package.sources.iter().filter(|s| s.0.0 == "calleeName" && s.0.1.first() == Some(site));
    let ((_, args), object, lo, hi, producer) = names.next().ok_or(Error::BadSource)?;
    let [_, reference] = args.as_slice() else { return Err(Error::BadSource) };
    let mut ranges = package.sources.iter().filter(|s| s.0.0 == "rangeAt" && s.0.1.first() == Some(reference));
    let ((_, fields), blob, start, end, syntax) = ranges.next().ok_or(Error::BadSource)?;
    let [_, file, left, right] = fields.as_slice() else { return Err(Error::BadSource) };
    if names.next().is_some() || ranges.next().is_some() || object != blob || lo != left || hi != right
        || lo != start || hi != end || producer != syntax
    { return Err(Error::BadSource); }
    let mut sites = package.sources.iter().filter(|s| s.0.0 == "rangeAt" && s.0.1.first() == Some(site));
    let ((_, fields), origin, from, to, parser) = sites.next().ok_or(Error::BadSource)?;
    let [_, owner, first, last] = fields.as_slice() else { return Err(Error::BadSource) };
    // The api-slot subset permits a bare zero-argument call only. Its
    // expression starts at the reference and includes the parentheses.
    if sites.next().is_some() || owner != file || origin != blob || parser != syntax
        || from != first || to != last || first != left || last <= right
    { return Err(Error::BadSource); }
    Ok([file.clone(), reference.clone()])
}

impl Service<Policy> {
    /// The trusted caller supplies an independent approval for exactly this
    /// workspace and release. No public replay or search permission is used.
    pub fn position_source(
        &self,
        release: &str,
        args: [&str; 2],
        honey_id: &str,
        approved: &BTreeSet<[String; 2]>,
    ) -> Result<Excerpt, Error> {
        self.excerpt(release, args, honey_id, approved, |snapshot, grant, ids| {
            store_position::read(snapshot, grant, ids, BUDGET).map_err(source_error)
        })
    }

    /// Only the explicitly approved [target, site, callee] and R18 handle
    /// may open a call. R04 below checks the range without granting R04 access.
    pub fn call_excerpt(
        &self,
        release: &str,
        raw: [&str; 3],
        honey_id: &str,
        approved: &BTreeSet<[String; 3]>,
    ) -> Result<Excerpt, Error> {
        self.excerpt(release, raw, honey_id, approved, |snapshot, grant, ids| {
            let package = snapshot.package(grant).map_err(archive_error)?;
            let revision = snapshot.lease().revision(grant).map_err(failure)?;
            api_slot(package, revision, &self.policy.workspace, &ids[0])?;
            let position = name_position(package, &ids[1])?;
            let call = call_source::read(snapshot, grant, ids, BUDGET).map_err(source_error)?;
            let name = store_position::read(snapshot, grant, &position, BUDGET).map_err(source_error)?;
            if name != call { return Err(Error::BadSource); }
            Ok(call)
        })
    }

    fn excerpt<const N: usize>(
        &self,
        release: &str,
        args: [&str; N],
        honey_id: &str,
        approved: &BTreeSet<[String; N]>,
        read: impl FnOnce(&catalog::snapshot::Snapshot, &Grant, &[Nat; N]) -> Result<Excerpt, Error>,
    ) -> Result<Excerpt, Error> {
        if !self.policy.approved.contains_key(release) { return Err(Error::Forbidden); }
        permitted(args, approved)?;
        let grant = self.catalog.connect("desktop-position-source".into()).map_err(failure)?;
        let result = (|| {
            self.authorize(&grant)?;
            // Fresh physical verification, even if the search index or a
            // previous proof still retains the old in-memory package.
            let snapshot = self.catalog.snapshot(&grant, release, RULES, Instant::now() + DEADLINE)
                .map_err(archive_error)?;
            let check = || {
                self.authorize(&grant)?;
                let revision = snapshot.lease().revision(&grant).map_err(failure)?;
                if revision.id != release || revision.rules != RULES { return Err(Error::Forbidden); }
                Ok(())
            };
            let package = snapshot.package(&grant).map_err(archive_error)?;
            if package.release != release || package.schema != RULES || !self.policy.allows(package) {
                return Err(Error::Forbidden);
            }
            let ids = subject(&self.policy.workspace, release, args, &package.ids, honey_id)?;
            check()?;
            let result = read(&snapshot, &grant, &ids);
            check()?;
            let excerpt = result?;
            if excerpt.bytes.is_empty() || excerpt.bytes.len() > 64 * 1024
                || excerpt.start.checked_add(excerpt.bytes.len()) != Some(excerpt.end)
                || std::str::from_utf8(&excerpt.bytes).is_err()
            { return Err(Error::BadSource); }
            check()?;
            Ok(excerpt)
        })();
        self.catalog.revoke(&grant).map_err(failure)?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_core::package::ObjectId;

    #[test]
    fn call_authority_binds_target_site_and_callee_in_order() {
        let approved = BTreeSet::from([["1", "2", "3"], ["4", "5", "6"]].map(|v| v.map(str::to_owned)));
        let domain = [1, 2, 3, 4, 5, 6].map(Nat::from);
        let args = ["1", "2", "3"];
        let handle = wire::handle("w", "a", "R18", &domain[..3]).unwrap();
        assert_eq!(permitted(args, &approved), Ok(()));
        assert_eq!(subject("w", "a", args, &domain, &handle).unwrap(), [1, 2, 3].map(Nat::from));
        for wrong in [["4", "2", "3"], ["1", "5", "3"], ["1", "2", "6"], ["1", "3", "2"]] {
            assert_eq!(permitted(wrong, &approved), Err(Error::Forbidden));
            assert_eq!(subject("w", "a", wrong, &domain, &handle), Err(Error::ReplayMismatch));
        }
        for bad in ["", "00", "+1", &"9".repeat(129)] {
            let raw = [bad, "2", "3"];
            assert_eq!(permitted(raw, &BTreeSet::from([raw.map(str::to_owned)])), Err(Error::Forbidden));
        }
        for (w, r, op) in [("x", "a", "R18"), ("w", "b", "R18"), ("w", "a", "R14")] {
            let other = wire::handle(w, r, op, &domain[..3]).unwrap();
            assert_eq!(subject("w", "a", args, &domain, &other), Err(Error::ReplayMismatch));
        }
    }

    fn fixture(mode: &str) -> (Package, Revision) {
        use triai_core::workspace::{Inputs, Mount};
        let mount = |name: &str, ch: &str| Mount {
            repository: name.into(), selection: Selection::Commit(ch.repeat(40)),
        };
        let grammar = "e".repeat(64);
        let inputs = Inputs {
            workspace: "w".into(), producer: "triai-syntax".into(), coverage: b"tracked-languages/1".to_vec(),
            root: mount("root", "a"), dependencies: [("api".into(), mount("dependency", "b"))].into(),
            configuration: identity_key(&[mode, &grammar]).into_bytes(),
        };
        let snapshot = inputs.resolve(|m| {
            let Selection::Commit(commit) = &m.selection else { return None };
            Some(triai_core::workspace::Revision {
                commit: commit.clone(), tree: "c".repeat(40), parents: vec![], changes: Default::default(),
            })
        }).unwrap();
        let publication = Publication {
            release: "a".into(), runs: BTreeSet::new(), review_manifest: "empty/1".into(),
            target: Target { generation: 1, fingerprint: snapshot.fingerprint() },
        };
        let manifest = snapshot.archive(&publication).unwrap();
        let revision = Revision {
            id: "a".into(), rules: RULES.into(),
            target: triai_core::session::Target { generation: 1, fingerprint: snapshot.fingerprint() },
        };
        let syntax = identity_key(&["triai-syntax", &grammar]);
        let blob = ObjectId::Number(261.into());
        let package = Package {
            schema: RULES.into(), release: "a".into(), parent: None, approvals: vec![],
            ids: vec![], dictionary: vec![], rows: vec![],
            sources: vec![
                (("validTarget".into(), vec![256.into()]), ObjectId::Number(260.into()),
                    0.into(), (manifest.len() as u64).into(), identity_key(&["inventory", "1"])),
                (("calleeName".into(), vec![257.into(), 258.into()]), blob.clone(),
                    0.into(), 6.into(), syntax.clone()),
                (("rangeAt".into(), vec![258.into(), 259.into(), 0.into(), 6.into()]),
                    blob.clone(), 0.into(), 6.into(), syntax.clone()),
                (("rangeAt".into(), vec![257.into(), 259.into(), 0.into(), 8.into()]),
                    blob.clone(), 0.into(), 8.into(), syntax),
            ],
            objects: vec![(ObjectId::Number(260.into()), manifest), (blob, b"lookup()".to_vec())],
        };
        (package, revision)
    }

    #[test]
    fn call_grant_cannot_upgrade_a_syntax_only_archive_or_change_the_target() {
        let (plain, revision) = fixture("default");
        assert_eq!(api_slot(&plain, &revision, "w", &256.into()), Err(Error::Forbidden));
        let (bound, mut revision) = fixture("api-slot/1");
        assert_eq!(api_slot(&bound, &revision, "w", &256.into()), Ok(()));
        assert_eq!(api_slot(&bound, &revision, "x", &256.into()), Err(Error::Forbidden));
        assert_eq!(api_slot(&bound, &revision, "w", &257.into()), Err(Error::ReplayMismatch));
        revision.target.fingerprint = "other".into();
        assert_eq!(api_slot(&bound, &revision, "w", &256.into()), Err(Error::Forbidden));
    }

    #[test]
    fn call_token_requires_a_unique_matching_position_source() {
        let (p, _) = fixture("api-slot/1");
        let check = |p: &Package| name_position(p, &257.into());
        assert_eq!(check(&p), Ok([259, 258].map(Nat::from)));
        for index in [1, 2, 3] {
            let mut duplicate = p.clone();
            duplicate.sources.push(p.sources[index].clone());
            assert_eq!(check(&duplicate), Err(Error::BadSource));
        }
        let mut changed = p.clone();
        changed.sources[1].3 = 8.into();
        assert_eq!(check(&changed), Err(Error::BadSource));
        let mut changed = p;
        changed.sources[1].1 = ObjectId::Number(260.into());
        assert_eq!(check(&changed), Err(Error::BadSource));
    }

    #[test]
    fn approvals_bind_file_and_position_together() {
        assert_eq!(permitted(["1","2"], &BTreeSet::new()), Err(Error::Forbidden));
        let approved = BTreeSet::from([["1","2"],["3","4"]].map(|pair|pair.map(str::to_owned)));
        assert_eq!(permitted(["1","2"], &approved), Ok(()));
        for raw in [["1","4"],["3","2"],["2","1"],["01","2"]] {
            assert_eq!(permitted(raw, &approved), Err(Error::Forbidden));
        }
    }

    #[test]
    fn handle_binds_exact_domain_workspace_release_and_relation() {
        let big = "18446744073709551619";
        let domain = [Nat::from(1), serde_json::from_str(big).unwrap()];
        let handle = wire::handle("w","a","R04",&domain).unwrap();
        let check = |raw, id: &str| subject("w","a",raw,&domain,id);
        assert_eq!(check(["1",big], &handle).unwrap(), domain);
        for raw in [["01",big],["2",big],["1","-1"]] {
            assert_eq!(check(raw, &handle), Err(Error::BadQuery));
        }
        assert_eq!(check([big,"1"], &handle), Err(Error::ReplayMismatch));
        for (workspace,release,relation) in [("x","a","R04"),("w","b","R04"),("w","a","R18")] {
            let other = wire::handle(workspace, release, relation, &domain).unwrap();
            assert_eq!(check(["1",big], &other), Err(Error::ReplayMismatch));
        }
    }
}
