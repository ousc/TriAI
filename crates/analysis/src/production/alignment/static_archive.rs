//! Replay compiler-selected static declarations only. The optional side input
//! is independently pinned, never an authority for dispatch or execution.
use super::*;
use serde_json::Value as V;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, fs, io, path::Path, rc::Rc};
#[path = "ast_bindings.rs"]
mod ast_bindings;
type Pos = (usize, usize);
fn bounds(n: &V) -> Option<Pos> {
    let x = &n["range"]["begin"];
    let y = &n["range"]["end"];
    let a = x["offset"].as_u64()?;
    let b = y["offset"].as_u64()?.checked_add(y["tokLen"].as_u64()?)?;
    (a < b).then_some((a as usize, b as usize))
}
fn kids(n: &V) -> &[V] {
    n["inner"].as_array().map_or(&[], Vec::as_slice)
}
fn offset(loc: &V) -> Option<usize> {
    loc["offset"].as_u64().map(|v| v as usize)
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn bad() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid static compiler archive",
    )
}
type Params = Vec<(Pos, usize)>;
#[derive(Default)]
struct Imports {
    definitions: BTreeMap<String, Option<(File, Pos, Params)>>,
    references: Vec<(File, Pos, String, Vec<Pos>, usize)>,
}
struct Bound {
    callee: File,
    definition: Pos,
    site: Pos,
    slots: Vec<(Pos, Pos, usize)>,
}
struct Unit {
    file: File,
    hash: String,
    sites: BTreeMap<usize, Option<Bound>>,
    scopes: BTreeMap<Pos, Option<ast_bindings::Facts>>,
}
struct Data {
    digest: String,
    units: BTreeMap<(String, String), Unit>,
}
thread_local! {static ACTIVE:RefCell<Option<Rc<Data>>>=const{RefCell::new(None)};}
pub struct StaticArchive {
    data: Rc<Data>,
    pub receipt: V,
}
impl Drop for StaticArchive {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.replace(None));
    }
}
impl StaticArchive {
    /// Never read outside the pinned input. Absence means baseline operation,
    /// while any invalid explicit pin fails the entire run before scanning.
    pub fn pinned(
        input: &Path,
        snapshot: &str,
        catalog: &str,
        source: impl Fn(&File) -> Option<String>,
    ) -> io::Result<Option<Self>> {
        let lock = input.join("compiler-evidence.lock.json");
        let raw = match regular(&lock) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let pin: V = serde_json::from_slice(&raw)?;
        if pin["format"] != "static-ast/1"
            || pin["source_snapshot_sha256"] != snapshot
            || pin["catalog"] != catalog
        {
            return Err(bad());
        }
        let dir = input.join("compiler-evidence");
        let mut archive = Self::load(&dir, pin["sha256"].as_str().ok_or_else(bad)?)?;
        for unit in archive.data.units.values() {
            if source(&unit.file).as_deref() != Some(unit.hash.as_str()) {
                return Err(bad());
            }
        }
        archive.receipt = serde_json::json!({"format":"static-ast/1","scope":"static-declaration","sha256":archive.data.digest,"source_snapshot_sha256":snapshot,"catalog":catalog,"lock_sha256":hash(&raw),"units":archive.data.units.len()});
        Ok(Some(archive))
    }
    #[cfg(test)]
    pub fn open() -> io::Result<Option<Self>> {
        let dir = std::env::var_os("TRIAI_CLANG_PROOF_DIR");
        let expected = std::env::var_os("TRIAI_CLANG_PROOF_SHA256");
        if dir.is_none() && expected.is_none() {
            return Ok(None);
        }
        let dir = dir.ok_or_else(bad)?;
        let dir = Path::new(&dir);
        Self::load(
            dir,
            expected
                .as_deref()
                .and_then(|v| v.to_str())
                .ok_or_else(bad)?,
        )
        .map(Some)
    }
    fn load(dir: &Path, expected: &str) -> io::Result<Self> {
        if !fs::symlink_metadata(dir)?.is_dir() {
            return Err(bad());
        }
        let bytes = regular(&dir.join("manifest.json"))?;
        let digest = hash(&bytes);
        if expected != digest {
            return Err(bad());
        }
        let m: V = serde_json::from_slice(&bytes)?;
        if m["format"] != "static-ast/1"
            || m["compiler"].as_str().is_none_or(|x| x.trim().is_empty())
        {
            return Err(bad());
        }
        let mut units = BTreeMap::new();
        let mut imports = Imports::default();
        for (i, v) in m["units"].as_array().ok_or_else(bad)?.iter().enumerate() {
            if v["status"] != 0 || v["argv"].as_array().is_none() {
                return Err(bad());
            }
            let raw = regular(&dir.join(format!("{i}.ast")))?;
            if v["sha256"] != hash(&raw) {
                return Err(bad());
            }
            let file: File = serde_json::from_value(v["file"].clone())?;
            let args = v["argv"].as_array().ok_or_else(bad)?;
            if args.last().and_then(V::as_str) != Some(&file.path)
                || !args.iter().any(|v| v == "-ast-dump=json")
                || !args.iter().any(|v| v == "-fsyntax-only")
            {
                return Err(bad());
            }
            let mut scopes = BTreeMap::new();
            let sites = read_sites(&raw, &file, &mut scopes, &mut imports)?;
            let key = (file.repo.clone(), file.path.clone());
            if units
                .insert(
                    key,
                    Unit {
                        file,
                        hash: v["source"].as_str().ok_or_else(bad)?.into(),
                        sites,
                        scopes,
                    },
                )
                .is_some()
            {
                return Err(bad());
            }
        }
        if units.is_empty() {
            return Err(bad());
        }
        // Clang declaration IDs are TU-local. Only a unique externally linked
        // method with the same ABI, type and frozen source domain can cross.
        for (source, site, key, args, arity) in imports.references {
            let Some(Some((callee, definition, params))) = imports.definitions.get(&key) else {
                continue;
            };
            if callee.repo != source.repo
                || callee.commit != source.commit
                || callee.config != source.config
                || callee == &source
                || arity != params.len()
            {
                continue;
            }
            let u = units.get_mut(&(source.repo, source.path)).ok_or_else(bad)?;
            let Some(row) = u.sites.get_mut(&site.0) else {
                continue;
            };
            if row.is_some() {
                continue;
            }
            *row = Some(Bound {
                callee: callee.clone(),
                definition: *definition,
                site,
                slots: args
                    .into_iter()
                    .zip(params)
                    .map(|(a, &(b, k))| (a, b, k))
                    .collect(),
            });
        }
        let data = Rc::new(Data { units, digest });
        if ACTIVE.with(|a| a.borrow().is_some()) {
            return Err(bad());
        }
        ACTIVE.with(|a| a.replace(Some(data.clone())));
        Ok(Self {
            data,
            receipt: V::Null,
        })
    }
}
fn regular(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(bad());
    }
    fs::read(path)
}
fn token(loc: &V) -> Option<Pos> {
    let start = offset(loc)?;
    let end = start.checked_add(loc["tokLen"].as_u64()? as usize)?;
    (end > start).then_some((start, end))
}
fn read_sites(
    raw: &[u8],
    file: &File,
    scopes: &mut BTreeMap<Pos, Option<ast_bindings::Facts>>,
    imports: &mut Imports,
) -> io::Result<BTreeMap<usize, Option<Bound>>> {
    let path = &file.path;
    let mut declared = BTreeMap::new();
    let signature = |node: &V| -> Option<String> {
        if node["kind"] != "CXXMethodDecl"
            || node["virtual"] == true
            || node["variadic"] == true
            || kids(node).iter().any(|x| x["kind"] == "OverrideAttr")
        {
            return None;
        }
        let m = node["mangledName"].as_str()?;
        if m.is_empty() || m.contains("_GLOBAL__N") {
            return None;
        }
        Some(format!("{}:{}", m, node["type"]["qualType"].as_str()?))
    };
    let mut defs = BTreeMap::new();
    let mut calls = vec![];
    let mut excluded = BTreeSet::new();
    for item in serde_json::Deserializer::from_slice(raw).into_iter::<V>() {
        let tree = item?;
        // Filtered dumps may start at a namespace or linkage block. Clang
        // elides repeated filenames. Inherit only through lexical containers,
        // never from a sibling, an include or an expansion.
        let mut pending_scopes = vec![(&tree, false)];
        while let Some((root, inherited)) = pending_scopes.pop() {
            let loc = &root["loc"];
            let in_source = loc["includedFrom"].is_null()
                && loc["expansionLoc"].is_null()
                && loc["spellingLoc"].is_null()
                && loc["file"]
                    .as_str()
                    .map_or(inherited, |name| name == path.as_str());
            if matches!(
                root["kind"].as_str(),
                Some("NamespaceDecl" | "LinkageSpecDecl")
            ) {
                pending_scopes.extend(kids(root).iter().rev().map(|child| (child, in_source)));
                continue;
            }
            for child in std::iter::once(root).chain(kids(root)) {
                if let (Some(id), Some(name)) = (child["id"].as_str(), signature(child)) {
                    declared.insert(id.to_string(), name);
                }
            }
            if root["virtual"] == true
                || root["variadic"] == true
                || kids(root).iter().any(|x| x["kind"] == "OverrideAttr")
            {
                excluded.insert(root["id"].clone().to_string());
                excluded.insert(root["previousDecl"].clone().to_string());
                continue;
            }
            if !in_source || !kids(root).iter().any(|v| v["kind"] == "CompoundStmt") {
                continue;
            }
            let Some(pos) = token(&root["loc"]) else {
                continue;
            };
            if scopes
                .insert(pos, Some(ast_bindings::Facts::collect(root)))
                .is_some()
            {
                scopes.insert(pos, None);
            }
            let Some(formals) = kids(root)
                .iter()
                .filter(|v| v["kind"] == "ParmVarDecl")
                .map(|v| Some((bounds(v)?, offset(&v["loc"])?)))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if let Some(mut name) = signature(root) {
                // The out-of-line spelling of a method signature can be shorter
                // inside namespace scope. Use the header declaration only when
                // Clang links the redeclaration and both ABI names match.
                if let Some(header) = root["previousDecl"]
                    .as_str()
                    .and_then(|id| declared.get(id))
                    && header.split_once(':').map(|v| v.0) == name.split_once(':').map(|v| v.0)
                {
                    name = header.clone();
                }
                if imports
                    .definitions
                    .insert(name.clone(), Some((file.clone(), pos, formals.clone())))
                    .is_some()
                {
                    imports.definitions.insert(name, None);
                }
            }
            for id in ["id", "previousDecl"] {
                if let Some(q) = root[id].as_str() {
                    if defs.insert(q.to_owned(), (pos, formals.clone())).is_some() {
                        excluded.insert(root[id].to_string());
                    }
                }
            }
            // A Clang subtree (notably a lambda body) can be exposed through
            // more than one AST path. Only coalesce an identical call expression
            // within this declaration. Different IDs or payloads at the same
            // position must still reach the ambiguity check below.
            let mut seen_calls = BTreeMap::new();
            let mut pending = vec![root];
            while let Some(v) = pending.pop() {
                pending.extend(kids(v));
                if !matches!(v["kind"].as_str(), Some("CallExpr" | "CXXMemberCallExpr")) {
                    continue;
                }
                if let Some(id) = v["id"].as_str().filter(|id| !id.is_empty())
                    && seen_calls.insert(id, v) == Some(v)
                {
                    continue;
                }
                let Some((mut r, args)) = kids(v).split_first() else {
                    continue;
                };
                while r["kind"] == "ImplicitCastExpr" && kids(r).len() == 1 {
                    r = &kids(r)[0]
                }
                let Some(target) = r["referencedMemberDecl"]
                    .as_str()
                    .or_else(|| r["referencedDecl"]["id"].as_str())
                else {
                    continue;
                };
                let Some(site) = token(&r["range"]["end"]) else {
                    continue;
                };
                let explicit = args
                    .iter()
                    .take_while(|a| a["kind"] != "CXXDefaultArgExpr")
                    .count();
                if !args[explicit..]
                    .iter()
                    .all(|v| v["kind"] == "CXXDefaultArgExpr")
                {
                    continue;
                }
                let Some(actual) = args[..explicit]
                    .iter()
                    .map(bounds)
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                calls.push((site, target.to_string(), actual, args.len()))
            }
        }
    }
    let mut sites = BTreeMap::new();
    let mut repeated = BTreeSet::new();
    for (site, target, actual, arity) in calls {
        if !defs.contains_key(&target)
            && !excluded.contains(&V::String(target.clone()).to_string())
            && let Some(name) = declared.get(&target)
        {
            imports
                .references
                .push((file.clone(), site, name.clone(), actual.clone(), arity));
        }
        let entry = defs
            .get(&target)
            .filter(|(_, p)| {
                p.len() == arity && !excluded.contains(&V::String(target.clone()).to_string())
            })
            .map(|(def, params)| Bound {
                callee: file.clone(),
                definition: *def,
                site,
                slots: actual
                    .into_iter()
                    .zip(params)
                    .map(|(a, &(b, k))| (a, b, k))
                    .collect(),
            });
        if sites.insert(site.0, entry).is_some() {
            repeated.insert(site.0);
            sites.insert(site.0, None);
        }
    }
    imports
        .references
        .retain(|(f, s, _, _, _)| f != file || !repeated.contains(&s.0));
    Ok(sites)
}
// Match the occurrence and its resolved definition, never a name. Only units
// whose entire text was revalidated can contribute an argument witness.
pub(super) fn incoming(
    file: &File,
    text: &str,
    p: &Point,
    s: &mut Slice,
    edges: &[Call],
    load: &dyn Fn(&File) -> Option<String>,
) {
    let Some(data) = ACTIVE.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(u) = data.units.get(&(file.repo.clone(), file.path.clone())) else {
        return;
    };
    if &u.file != file || hash(text.as_bytes()) != u.hash {
        return;
    }
    for e in edges {
        if !current(text, &e.site) || !e.id.starts_with("navigation:") {
            continue;
        }
        let Some(Some(b)) = u.sites.get(&e.site.start) else {
            continue;
        };
        if b.callee != e.callee {
            continue;
        }
        // A call projection is a context for outgoing actuals. Importing
        // every unrelated caller here consumes the frontier before the call.
        let incoming = !(p.op == "projection" && p.outcome == "call")
            && e.callee == *file
            && p.decl.start <= b.definition.0
            && b.definition.1 <= p.decl.end;
        // Include an already traversed reaching definition as well as
        // direct guard/effect calls. Never collect unrelated calls in scope.
        let outgoing = s
            .calls
            .iter()
            .any(|call| call.id == e.id && call.site == e.site && call.callee == e.callee)
            || [&p.guard, &p.effect]
                .iter()
                .any(|q| q.start <= e.site.start && q.end >= e.site.end);
        if b.definition != (e.definition.start, e.definition.end)
            || b.site != (e.site.start, e.site.end)
            || (!incoming && !outgoing)
        {
            continue;
        }
        let loaded;
        let target = if file == &e.callee {
            text
        } else {
            let Some(v) = load(&e.callee) else { continue };
            let Some(unit) = data
                .units
                .get(&(e.callee.repo.clone(), e.callee.path.clone()))
            else {
                continue;
            };
            if hash(v.as_bytes()) != unit.hash {
                continue;
            }
            loaded = v;
            &loaded
        };
        if !current(target, &e.definition) {
            continue;
        }
        if !b.slots.iter().all(|&(a, f, k)| {
            f.0 <= k
                && k < f.1
                && target.is_char_boundary(k)
                && text.get(a.0..a.1).is_some()
                && target.get(f.0..f.1).is_some()
        }) {
            continue;
        }
        if !advance(s, e.site.start) {
            break;
        }
        let mut c = e.clone();
        c.id = format!("clang-static:{}:{}", data.digest, e.id);
        c.confirmed = true;
        if outgoing {
            s.calls.retain(|v| v.id != e.id)
        }
        for (i, &(a, f, k)) in b.slots.iter().enumerate() {
            if !advance(s, a.0) {
                break;
            }
            let owner = format!("{}@{i}", c.id);
            let actual = span(text, a.0, a.1);
            summary::role(
                s,
                "argument",
                i,
                &owner,
                actual.clone(),
                "static-declaration",
            );
            summary::role(
                s,
                "formal",
                i,
                &owner,
                span(target, f.0, f.1),
                "static-declaration",
            );
            if incoming && p.decl.start <= k && k < p.decl.end {
                let name = text[k..f.1]
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("");
                if !name.is_empty() {
                    summary::role(s, "caller-input", i, name, actual, &c.id)
                }
            }
        }
        s.calls.push(c)
    }
    if s.calls.iter().any(|c| c.id.starts_with("clang-static:"))
        && s.calls.iter().all(|c| c.confirmed)
    {
        s.unknown.retain(|g| g != "unconfirmed-call")
    }
}

pub(super) fn bind_local(file: &File, text: &str, p: &Point, s: &mut Slice) {
    if s.unknown.is_empty() && p.controls.is_empty() {
        return;
    }
    let Some(data) = ACTIVE.with(|a| a.borrow().clone()) else {
        return;
    };
    let Some(u) = data.units.get(&(file.repo.clone(), file.path.clone())) else {
        return;
    };
    if &u.file != file || hash(text.as_bytes()) != u.hash {
        return;
    }
    let mut candidates = u.scopes.range((p.decl.start, 0)..(p.decl.end, 0));
    if let Some((_, Some(facts))) = candidates.next()
        && candidates.next().is_none()
    {
        facts.bind(text, p, s)
    }
}

impl StaticArchive {
    // Feed occurrences through the same navigation input as package bindings.
    // Only the sealed AST recheck in incoming() may promote these occurrences.
    pub fn navigation(
        &self,
        load: impl Fn(&File) -> Option<String>,
    ) -> io::Result<Vec<(File, Call)>> {
        let mut source = BTreeMap::new();
        for (key, unit) in &self.data.units {
            let text = load(&unit.file).ok_or_else(bad)?;
            if hash(text.as_bytes()) != unit.hash {
                return Err(bad());
            }
            source.insert(key, text);
        }
        let mut out = Vec::new();
        for (key, u) in &self.data.units {
            let text = &source[key];
            for b in u.sites.values().flatten() {
                let other = &source[&(b.callee.repo.clone(), b.callee.path.clone())];
                let (a, z) = b.site;
                let (l, r) = b.definition;
                if text.get(a..z).is_none() || other.get(l..r).is_none() {
                    continue;
                }
                let site = span(text, a, z);
                let definition = span(other, l, r);
                let id = format!(
                    "navigation:clang:{}:{}:{}",
                    self.data.digest, u.file.path, a
                );
                out.push((
                    u.file.clone(),
                    Call {
                        id,
                        site,
                        definition,
                        callee: b.callee.clone(),
                        confirmed: false,
                    },
                ))
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn implicit_defaults_do_not_shift_explicit_slots_or_bind_virtual_calls() {
        let loc = |offset| json!({"offset":offset,"tokLen":1});
        let range = |a, b| json!({"begin":loc(a),"end":loc(b)});
        let param =
            |start| json!({"kind":"ParmVarDecl","loc":loc(start+4),"range":range(start,start+4)});
        let mut target = json!({"id":"t","kind":"CXXMethodDecl","loc":{"offset":6,"file":"unit","tokLen":1},
          "inner":[param(10),param(16),{"kind":"CompoundStmt"}]});
        let caller = json!({"id":"u","kind":"CXXMethodDecl","loc":{"offset":36,"file":"unit","tokLen":1},
          "inner":[{"kind":"CompoundStmt","inner":[{"kind":"CXXMemberCallExpr","inner":[
            {"kind":"MemberExpr","referencedMemberDecl":"t","range":range(41,41)},
            {"kind":"DeclRefExpr","range":range(43,43)},{"kind":"CXXDefaultArgExpr"}]}]}]});
        let file = File {
            path: "unit".into(),
            ..Default::default()
        };
        let scan = |decl: &V| {
            read_sites(
                format!("{decl}\n{caller}").as_bytes(),
                &file,
                &mut BTreeMap::new(),
                &mut Imports::default(),
            )
            .unwrap()
        };
        assert_eq!(
            scan(&target)[&41].as_ref().unwrap().slots,
            vec![((43, 44), (10, 15), 14)]
        );
        target["virtual"] = V::Bool(true);
        assert!(scan(&target)[&41].is_none());
    }
    #[test]
    fn namespace_calls_keep_identity_and_reject_distinct_nodes_at_one_site() {
        let file = File {
            path: "source".into(),
            ..Default::default()
        };
        let template = json!({"kind":"CXXMemberCallExpr","id":"expr","inner":[
            {"kind":"MemberExpr","referencedMemberDecl":"callee",
              "range":{"end":{"offset":46,"tokLen":1}}}]});
        let caller = json!({"kind":"FunctionDecl","id":"caller","loc":{"offset":34,"tokLen":1},
            "inner":[{"kind":"CompoundStmt","inner":[template,template]}]});
        let scan = |caller: &V| {
            let tree = json!({"kind":"NamespaceDecl","loc":{"file":"source"},"inner":[
                {"kind":"CXXMethodDecl","id":"callee","loc":{"offset":5,"tokLen":1},
                 "inner":[{"kind":"CompoundStmt"}]},
                {"kind":"NamespaceDecl","loc":{"offset":23,"tokLen":1},"inner":[caller]}]});
            read_sites(
                &serde_json::to_vec(&tree).unwrap(),
                &file,
                &mut BTreeMap::new(),
                &mut Imports::default(),
            )
            .unwrap()
        };
        assert_eq!(scan(&caller)[&46].as_ref().unwrap().definition, (5, 6));
        let mut other = caller.clone();
        other["inner"][0]["inner"][1]["id"] = json!("second");
        assert!(scan(&other)[&46].is_none());
        other = caller.clone();
        other["inner"][0]["inner"][1]["inner"][0]["referencedMemberDecl"] = json!("another");
        assert!(scan(&other)[&46].is_none());
        other = caller.clone();
        other["loc"]["includedFrom"] = json!({"file":"source"});
        assert!(scan(&other).is_empty());
        other = caller;
        other["loc"]["file"] = json!("other");
        assert!(scan(&other).is_empty());
    }
}
