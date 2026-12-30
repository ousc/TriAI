//! Replay compiler-selected static declarations only. The optional side input
//! is independently pinned, never an authority for dispatch or execution.
use super::*;
use serde_json::Value as V;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, fs, io, path::Path, rc::Rc};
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
struct Bound {
    definition: usize,
    slots: Vec<(Pos, Pos, usize)>,
}
struct Unit {
    file: File,
    hash: String,
    sites: BTreeMap<usize, Option<Bound>>,
}
struct Data {
    digest: String,
    units: BTreeMap<(String, String), Unit>,
}
thread_local! {static ACTIVE:RefCell<Option<Rc<Data>>>=const{RefCell::new(None)};}
pub struct StaticArchive {
    data: Rc<Data>,
}
impl Drop for StaticArchive {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.replace(None));
    }
}
impl StaticArchive {
    pub fn digest(&self) -> &str {
        &self.data.digest
    }
    pub fn open() -> io::Result<Option<Self>> {
        let dir = std::env::var_os("TRIAI_CLANG_PROOF_DIR");
        let expected = std::env::var_os("TRIAI_CLANG_PROOF_SHA256");
        if dir.is_none() && expected.is_none() {
            return Ok(None);
        }
        let dir = dir.ok_or_else(bad)?;
        let dir = Path::new(&dir);
        let bytes = fs::read(dir.join("manifest.json"))?;
        let digest = hash(&bytes);
        if expected.as_deref().and_then(|v| v.to_str()) != Some(digest.as_str()) {
            return Err(bad());
        }
        let m: V = serde_json::from_slice(&bytes)?;
        if m["format"] != "static-ast/1" || m["compiler"].as_str().is_none() {
            return Err(bad());
        }
        let mut units = BTreeMap::new();
        for (i, v) in m["units"].as_array().ok_or_else(bad)?.iter().enumerate() {
            if v["status"] != 0 || v["argv"].as_array().is_none() {
                return Err(bad());
            }
            let raw = fs::read(dir.join(format!("{i}.ast")))?;
            if v["sha256"] != hash(&raw) {
                return Err(bad());
            }
            let file: File = serde_json::from_value(v["file"].clone())?;
            let sites = read_sites(&raw, &file.path)?;
            let key = (file.repo.clone(), file.path.clone());
            if units
                .insert(
                    key,
                    Unit {
                        file,
                        hash: v["source"].as_str().ok_or_else(bad)?.into(),
                        sites,
                    },
                )
                .is_some()
            {
                return Err(bad());
            }
        }
        let data = Rc::new(Data { units, digest });
        if ACTIVE.with(|a| a.borrow().is_some()) {
            return Err(bad());
        }
        ACTIVE.with(|a| a.replace(Some(data.clone())));
        Ok(Some(Self { data }))
    }
}
fn read_sites(raw: &[u8], path: &str) -> io::Result<BTreeMap<usize, Option<Bound>>> {
    let mut defs = BTreeMap::new();
    let mut calls = vec![];
    let mut excluded = BTreeSet::new();
    for item in serde_json::Deserializer::from_slice(raw).into_iter::<V>() {
        let root = item?;
        if root["virtual"] == true
            || root["variadic"] == true
            || kids(&root).iter().any(|x| x["kind"] == "OverrideAttr")
        {
            excluded.insert(root["id"].clone().to_string());
            excluded.insert(root["previousDecl"].clone().to_string());
            continue;
        }
        if root["loc"]["file"] != path
            || !root["loc"]["includedFrom"].is_null()
            || !kids(&root).iter().any(|v| v["kind"] == "CompoundStmt")
        {
            continue;
        }
        let Some(pos) = offset(&root["loc"]) else {
            continue;
        };
        let Some(formals) = kids(&root)
            .iter()
            .filter(|v| v["kind"] == "ParmVarDecl")
            .map(|v| Some((bounds(v)?, offset(&v["loc"])?)))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        for id in ["id", "previousDecl"] {
            if let Some(q) = root[id].as_str() {
                if defs.insert(q.to_owned(), (pos, formals.clone())).is_some() {
                    excluded.insert(root[id].to_string());
                }
            }
        }
        let mut pending = vec![&root];
        while let Some(v) = pending.pop() {
            pending.extend(kids(v));
            if !matches!(v["kind"].as_str(), Some("CallExpr" | "CXXMemberCallExpr")) {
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
            let Some(site) = offset(&r["range"]["end"]) else {
                continue;
            };
            let Some(actual) = args.iter().map(bounds).collect::<Option<Vec<_>>>() else {
                continue;
            };
            calls.push((site, target.to_string(), actual))
        }
    }
    let mut sites = BTreeMap::new();
    for (site, target, actual) in calls {
        let entry = defs
            .get(&target)
            .filter(|(_, p)| {
                p.len() == actual.len()
                    && !excluded.contains(&V::String(target.clone()).to_string())
            })
            .map(|(def, params)| Bound {
                definition: *def,
                slots: actual
                    .into_iter()
                    .zip(params)
                    .map(|(a, &(b, k))| (a, b, k))
                    .collect(),
            });
        if sites.insert(site, entry).is_some() {
            sites.insert(site, None);
        }
    }
    Ok(sites)
}
// Match the occurrence and its resolved definition, never a name. Only units
// whose entire text was revalidated can contribute an argument witness.
pub(super) fn incoming(file: &File, text: &str, p: &Point, s: &mut Slice, edges: &[Call]) {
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
        if e.callee != *file
            || !current(text, &e.site)
            || !current(text, &e.definition)
            || !e.id.starts_with("navigation:")
        {
            continue;
        }
        let Some(Some(b)) = u.sites.get(&e.site.start) else {
            continue;
        };
        let incoming = p.decl.start <= b.definition && b.definition < p.decl.end;
        let outgoing = [&p.guard, &p.effect]
            .iter()
            .any(|q| q.start <= e.site.start && q.end >= e.site.end);
        if b.definition != e.definition.start || (!incoming && !outgoing) {
            continue;
        }
        if !b
            .slots
            .iter()
            .all(|&(a, f, _)| text.get(a.0..a.1).is_some() && text.get(f.0..f.1).is_some())
        {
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
                span(text, f.0, f.1),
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
}
