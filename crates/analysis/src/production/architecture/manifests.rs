//! OpenHarmony metadata and GN literal external dependency declarations.
//! A module name alone cannot distinguish two exports. Rejoin by component
//! occurrence, literal GN owner, target and destination boundary. Resolution
//! is snapshot-wide so even a new duplicate invalidates the previous join.
//! No linking, execution, installation or effective GN selection is asserted.
use super::{Evidence, Fact, File, digest};
use serde::Deserialize;
use serde_json::value::RawValue as Raw;
use std::collections::BTreeMap;
pub const VERSION: &str = "ar04/part-declaration/1";

#[derive(Deserialize)]
struct Bundle<'a> {
    #[serde(borrow)]
    component: Part<'a>,
    #[serde(borrow)]
    segment: Segment<'a>,
}
#[derive(Deserialize)]
struct Segment<'a> {
    #[serde(borrow, rename = "destPath")]
    dest: &'a Raw,
}
#[derive(Deserialize)]
struct Part<'a> {
    #[serde(borrow)]
    name: &'a Raw,
    #[serde(borrow)]
    deps: Option<Deps<'a>>,
    #[serde(borrow)]
    build: Option<Build<'a>>,
}
#[derive(Deserialize)]
struct Deps<'a> {
    #[serde(default, borrow)]
    components: Vec<&'a Raw>,
}
#[derive(Deserialize)]
struct Build<'a> {
    #[serde(default, borrow)]
    inner_kits: Vec<&'a Raw>,
}
#[derive(Deserialize)]
struct Kit<'a> {
    #[serde(borrow)]
    name: &'a Raw,
}

fn literal(r: &Raw) -> Option<String> {
    serde_json::from_str(r.get()).ok()
}
fn atom(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"_.+-".contains(&v))
}
fn path(s: &str) -> bool {
    s.split('/').all(atom)
}
fn row(e: Evidence, kind: &str, subject: &str, object: &str) -> Fact {
    Fact {
        stage: "AR04".into(),
        kind: kind.into(),
        subject: subject.into(),
        object: object.into(),
        repo: e.file.repo.clone(),
        status: "declared".into(),
        attrs: BTreeMap::from([("rule".into(), VERSION.into())]),
        evidence: vec![e],
        ..Default::default()
    }
}
fn tag(r: &mut Fact, k: &str, v: &str) {
    r.attrs.insert(k.into(), v.into());
}
fn attr<'a>(r: &'a Fact, k: &str) -> &'a str {
    r.attrs.get(k).map_or("", String::as_str)
}
fn manifest(file: &File, s: &str, out: &mut Vec<Fact>) {
    let Ok(b) = serde_json::from_str::<Bundle>(s) else {
        return;
    };
    let ev = |v: &Raw| {
        let a = v.get().as_ptr() as usize - s.as_ptr() as usize;
        Evidence::at(file, s, a, a + v.get().len())
    };
    let c = b.component;
    let Some(name) = literal(c.name).filter(|v| atom(v)) else {
        return;
    };
    let dest = literal(b.segment.dest).unwrap_or_default();
    let dest = dest.trim_end_matches('/');
    let id = format!(
        "part:{}",
        digest(&(&file.repo, &file.config, &file.path, &name))
    );
    let mut r = row(ev(c.name), "component", &id, &name);
    r.stage = "AR02".into();
    tag(&mut r, "kind", "component");
    tag(&mut r, "target", &name);
    tag(&mut r, "destination", dest);
    tag(
        &mut r,
        "root",
        file.path.rsplit_once('/').map_or("", |x| x.0),
    );
    r.evidence.push(ev(b.segment.dest));
    out.push(r);
    for dep in c.deps.into_iter().flat_map(|d| d.components) {
        if let Some(v) = literal(dep).filter(|v| atom(v)) {
            out.push(row(ev(dep), "part-dependency", &id, &v))
        }
    }
    for item in c.build.into_iter().flat_map(|b| b.inner_kits) {
        let raw = serde_json::from_str::<Kit>(item.get()).map_or(item, |k| k.name);
        let Some(label) = literal(raw) else { continue };
        let mut x = row(ev(raw), "part-export", &id, &label);
        if let Some((root, target)) = label.strip_prefix("//").and_then(|s| s.split_once(':'))
            && path(root)
            && path(dest)
            && atom(target)
            && (dest == root || root.strip_prefix(dest).is_some_and(|x| x.starts_with('/')))
        {
            tag(&mut x, "target", target);
        } else {
            x.status = "unknown".into();
            x.gap = "target not a literal label under the declared destination".into()
        }
        out.push(x)
    }
}
struct Block<'a> {
    name: &'a str,
    header: (usize, usize),
    guard: Vec<(usize, usize)>,
    open: bool,
    owners: Vec<(&'a str, usize, usize)>,
    uses: Vec<Fact>,
}
fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('"')?.strip_suffix('"')
}
fn gn(file: &File, s: &str, out: &mut Vec<Fact>) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut ts = vec![];
    while i < b.len() {
        let a = i;
        match b[i] {
            b'#' => {
                while i < b.len() && b[i] != 10 {
                    i += 1
                }
                continue;
            }
            v if v.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1
                    }
                    i += 1
                }
                if i >= b.len() {
                    return;
                }
                i += 1
            }
            v if v.is_ascii_alphanumeric() || v == 95 => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == 95) {
                    i += 1
                }
            }
            b'+' if b.get(i + 1) == Some(&b'=') => i += 2,
            _ => i += s[i..].chars().next().unwrap().len_utf8(),
        }
        ts.push((&s[a..i], a, i));
    }
    let at = |n: usize| ts.get(n).map_or("", |v| v.0);
    let mut braces: Vec<Option<(usize, usize)>> = vec![];
    let mut active: Option<(usize, Block)> = None;
    for (n, &(token, start, end)) in ts.iter().enumerate() {
        match token {
            "{" => {
                let mut guard = None;
                if n >= 4 && at(n - 1) == ")" {
                    let mut d = 1;
                    let mut left = n - 1;
                    while left > 0 && d > 0 {
                        left -= 1;
                        match at(left) {
                            "(" => d -= 1,
                            ")" => d += 1,
                            _ => {}
                        }
                    }
                    if left > 0 && d == 0 {
                        let op = at(left - 1);
                        if op == "if" && (left < 2 || at(left - 2) != "else") {
                            guard = Some((ts[left - 1].1, ts[n - 1].2))
                        } else if active.is_none()
                            && left == n - 3
                            && !matches!(
                                op,
                                "template" | "if" | "foreach" | "set_defaults" | "declare_args"
                            )
                            && let Some(name) = unquote(at(n - 2)).filter(|v| atom(v))
                        {
                            active = Some((
                                braces.len(),
                                Block {
                                    name,
                                    header: (ts[left - 1].1, end),
                                    guard: braces.iter().flatten().copied().collect(),
                                    open: braces.contains(&None),
                                    owners: vec![],
                                    uses: vec![],
                                },
                            ));
                        }
                    }
                }
                braces.push(guard);
            }
            "}" => {
                if braces.pop().is_none() {
                    return;
                }
                if active.as_ref().is_some_and(|(d, _)| *d == braces.len()) {
                    let (_, block) = active.take().unwrap();
                    for mut r in block.uses {
                        r.evidence
                            .push(Evidence::at(file, s, block.header.0, block.header.1));
                        if let [(owner, a, z)] = block.owners.as_slice()
                            && atom(owner)
                            && !block.open
                        {
                            tag(&mut r, "owner", owner);
                            r.evidence.push(Evidence::at(file, s, *a, *z));
                        } else {
                            r.status = "candidate".into();
                            r.gap = "GN owner or enclosing scope unresolved".into()
                        }
                        out.push(r)
                    }
                }
            }
            "part_name" if at(n + 1) == "=" => {
                if let Some((depth, b)) = &mut active {
                    b.open |= braces.len() != *depth + 1 || at(n + 3) == "+";
                    b.owners.push((
                        unquote(at(n + 2)).unwrap_or(""),
                        start,
                        ts.get(n + 2).map_or(end, |v| v.2),
                    ));
                }
            }
            "external_deps" if matches!(at(n + 1), "=" | "+=") && at(n + 2) == "[" => {
                let Some((depth, block)) = &mut active else {
                    continue;
                };
                let guards = &braces[*depth + 1..];
                let mut j = n + 3;
                while j < ts.len() && !matches!(at(j), "]" | "{" | "}") {
                    if let Some(v) = unquote(at(j))
                        && matches!(at(j - 1), "[" | ",")
                        && matches!(at(j + 1), "]" | ",")
                        && let Some((part, target)) = v.split_once(':')
                        && atom(part)
                        && atom(target)
                    {
                        let mut x = row(
                            Evidence::at(file, s, ts[j].1, ts[j].2),
                            "gn-external",
                            block.name,
                            v,
                        );
                        tag(&mut x, "part", part);
                        tag(&mut x, "target", target);
                        x.evidence.push(Evidence::at(file, s, start, ts[n + 2].2));
                        for &(lo, hi) in block.guard.iter().chain(guards.iter().flatten()) {
                            if !x.condition.is_empty() {
                                x.condition.push_str(" && ")
                            }
                            x.condition.push_str(&s[lo..hi]);
                            x.evidence.push(Evidence::at(file, s, lo, hi));
                        }
                        if guards.contains(&None) {
                            x.status = "candidate".into();
                            x.gap = "unresolved conditional scope".into()
                        }
                        block.uses.push(x)
                    }
                    j += 1;
                }
            }
            _ => {}
        }
    }
}
pub fn scan(file: &File, s: &str, out: &mut Vec<Fact>) {
    if s.trim_start().starts_with('{') && s.contains("\"component\"") && s.contains("\"segment\"") {
        manifest(file, s, out)
    } else if file.path.ends_with(".gn") && s.contains("external_deps") {
        gn(file, s, out)
    }
}

pub fn resolve(facts: &[Fact], out: &mut Vec<Fact>) {
    let mut parts = BTreeMap::<_, Vec<_>>::new();
    let mut deps = BTreeMap::<_, Vec<_>>::new();
    let mut offers = BTreeMap::<_, Vec<_>>::new();
    for f in facts
        .iter()
        .filter(|f| attr(f, "rule") == VERSION && f.status == "declared" && !f.evidence.is_empty())
    {
        match f.kind.as_str() {
            "component" => parts.entry(f.object.as_str()).or_default().push(f),
            "part-dependency" => deps
                .entry((f.subject.as_str(), f.object.as_str()))
                .or_default()
                .push(f),
            "part-export" => offers
                .entry((f.subject.as_str(), attr(f, "target")))
                .or_default()
                .push(f),
            _ => {}
        }
    }
    for r in facts
        .iter()
        .filter(|r| r.kind == "gn-external" && attr(r, "rule") == VERSION && !r.evidence.is_empty())
    {
        let ev = &r.evidence[0].file;
        let Some(owners) = parts.get(attr(r, "owner")) else {
            continue;
        };
        let owned = owners
            .iter()
            .copied()
            .filter(|f| {
                let p = &f.evidence[0].file;
                let root = attr(f, "root");
                p.repo == ev.repo
                    && p.commit == ev.commit
                    && p.config == ev.config
                    && (root.is_empty()
                        || ev
                            .path
                            .strip_prefix(root)
                            .is_some_and(|tail| tail.starts_with('/')))
            })
            .collect::<Vec<_>>();
        let [owner] = owned.as_slice() else { continue };
        let part = attr(r, "part");
        let Some(providers) = parts.get(part) else {
            continue;
        };
        let need = deps.get(&(owner.subject.as_str(), part));
        for provider in providers {
            let kits = offers.get(&(provider.subject.as_str(), attr(r, "target")));
            let mut x = Fact {
                stage: "AR04".into(),
                kind: "contract".into(),
                repo: r.repo.clone(),
                subject: owner.subject.clone(),
                object: provider.subject.clone(),
                target_repo: provider.repo.clone(),
                condition: r.condition.clone(),
                status: "candidate".into(),
                evidence: r.evidence.clone(),
                ..Default::default()
            };
            tag(&mut x, "rule", VERSION);
            tag(&mut x, "resource_kind", "gn-external");
            tag(&mut x, "resource", &r.object);
            tag(
                &mut x,
                "scope",
                "static declaration only; effective selection and linking unobserved",
            );
            tag(&mut x, "consumer_target", &r.subject);
            for src in [*owner, *provider]
                .into_iter()
                .chain(need.into_iter().flatten().copied())
                .chain(kits.into_iter().flatten().copied())
            {
                x.evidence.extend_from_slice(&src.evidence)
            }
            x.gap = if r.status != "declared" {
                &r.gap
            } else if providers.len() != 1 {
                "ambiguous provider"
            } else if ev.config != provider.evidence[0].file.config {
                "configuration mismatch"
            } else if need.is_none() {
                "component dependency not declared"
            } else if !kits.is_some_and(|s| s.len() == 1) {
                "unique destination-bounded export not established"
            } else {
                x.status = "verified".into();
                tag(&mut x, "label", &kits.unwrap()[0].object);
                ""
            }
            .into();
            out.push(x)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = r#"{"component":{"name":"worker","deps":{"components":["engine"]}},"segment":{"destPath":"units/job"}}"#;
    const OFFER: &str = r#"{"component":{"name":"engine","build":{"inner_kits":[{"name":"//modules/alg/lib:compute"}]}},"segment":{"destPath":"modules/alg"}}"#;
    const CALL: &str = r#"shared_library("job"){
  if (enabled) {
   external_deps += ["engine:compute"]
  }
  part_name = "worker"
 }"#;
    fn check(s: &str, refs: &str, p: &str, dup: bool) -> Vec<Fact> {
        let mut rows = vec![];
        for (repo, path, text) in [
            ("a", "metadata", s),
            ("a", "src/graph.gn", refs),
            ("b", "other", p),
            ("c", "dup", if dup { p } else { "" }),
        ] {
            let start = rows.len();
            scan(
                &File {
                    path: path.into(),
                    repo: repo.into(),
                    ..Default::default()
                },
                text,
                &mut rows,
            );
            for x in &rows[start..] {
                for e in &x.evidence {
                    assert_eq!(e.text, text[e.start..e.end])
                }
            }
        }
        let mut out = vec![];
        resolve(&rows, &mut out);
        out.retain(|f| f.status == "verified");
        out
    }
    #[test]
    fn declaration_only() {
        let x = check(SOURCE, CALL, OFFER, false);
        assert_eq!(x.len(), 1);
        assert_eq!(x[0].condition, "if (enabled)");
        assert_eq!(attr(&x[0], "label"), "//modules/alg/lib:compute");
        assert!(x[0].evidence.len() >= 8);
    }
    #[test]
    fn no_name_only_binding() {
        assert!(check(SOURCE, CALL, OFFER, true).is_empty());
        assert!(check(SOURCE, &CALL.replace("worker", "alt"), OFFER, false).is_empty());
        assert!(check(SOURCE, CALL, &OFFER.replace("alg/lib", "algX/lib"), false).is_empty());
        assert!(check(SOURCE, CALL, &OFFER.replace("compute", "other"), false).is_empty());
        assert!(check(&SOURCE.replace("engine", "alt"), CALL, OFFER, false).is_empty());
        assert!(
            check(
                SOURCE,
                &CALL.replace("external_deps", "# external_deps"),
                OFFER,
                false
            )
            .is_empty()
        );
    }
}
