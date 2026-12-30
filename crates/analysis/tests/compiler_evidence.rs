use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
use triai_analysis::production::alignment::{
    Call, File, Point,
    slice::{StaticArchive, trace_with_edges},
    span,
};

const SOURCE: &str = "bool check(float y){return false;} bool check(int x){return x>0;} bool dispatch(){return check(1);}";
fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn exercise(virtual_method: bool, duplicate: bool) {
    let input = Temp(std::env::temp_dir().join(format!(
        "static-proof-{}-{virtual_method}-{duplicate}",
        std::process::id()
    )));
    fs::create_dir(&input.0).unwrap();
    let dir = input.0.join("compiler-evidence");
    fs::create_dir(&dir).unwrap();
    let file = File {
        repo: "library".into(),
        commit: "abc".into(),
        path: "unit.cpp".into(),
        config: "frozen".into(),
    };
    let start = SOURCE.find("check(int").unwrap();
    let site = SOURCE.rfind("check").unwrap();
    let def = |id: &str, pos: usize, kind: &str, virt: bool| {
        json!({"id":id,"virtual":virt,"name":"check","loc":{"file":file.path,"offset":pos,"tokLen":5},"inner":[
        {"kind":"ParmVarDecl","loc":{"offset":pos+7+kind.len()},"range":{"begin":{"offset":pos+6},"end":{"offset":pos+7+kind.len(),"tokLen":1}}},{"kind":"CompoundStmt"}]})
    };
    let call = json!({"kind":"CallExpr","inner":[{"referencedDecl":{"id":"int"},"range":{"end":{"offset":site,"tokLen":5}}},{"range":{"begin":{"offset":site+6},"end":{"offset":site+6,"tokLen":1}}}]});
    let root = json!({"id":"caller","loc":{"file":file.path,"offset":SOURCE.find("dispatch").unwrap(),"tokLen":8},"inner":[{"kind":"CompoundStmt","inner":vec![call; if duplicate{2}else{1}]}]});
    let raw = format!(
        "{}\n{}\n{}",
        def("float", SOURCE.find("check").unwrap(), "float", false),
        def("int", start, "int", virtual_method),
        root
    );
    let source_hash = sha(SOURCE.as_bytes());
    let manifest=json!({"format":"static-ast/1","compiler":"test","units":[{"status":0,"argv":["clang++","-Xclang","-ast-dump=json","-fsyntax-only",file.path],"source":source_hash,"file":file,"sha256":sha(raw.as_bytes())}]}).to_string();
    fs::write(dir.join("0.ast"), raw).unwrap();
    fs::write(dir.join("manifest.json"), &manifest).unwrap();
    let load = |snap: &str, catalog: &str, hash: &str| {
        StaticArchive::pinned(&input.0, snap, catalog, |f| {
            (f == &file).then(|| hash.to_owned())
        })
    };
    assert!(load("s", "c", &source_hash).unwrap().is_none());
    let lock=json!({"format":"static-ast/1","sha256":sha(manifest.as_bytes()),"source_snapshot_sha256":"s","catalog":"c"}).to_string();
    fs::write(input.0.join("compiler-evidence.lock.json"), &lock).unwrap();
    assert!(load("changed", "c", &source_hash).is_err());
    assert!(load("s", "new", &source_hash).is_err());
    assert!(load("s", "c", "stale").is_err());
    let pin = load("s", "c", &source_hash).unwrap().unwrap();
    assert_eq!(pin.receipt["lock_sha256"], sha(lock.as_bytes()));
    let guard = SOURCE.find("x>0").unwrap();
    let point = Point {
        outcome: "diagnostic".into(),
        decl: span(SOURCE, start - 5, start + 12),
        guard: span(SOURCE, guard, guard + 3),
        effect: span(SOURCE, guard, guard + 3),
        ..Default::default()
    };
    let read = |text: &str, pos: usize, len: usize| {
        let edges = [Call {
            id: "navigation:1".into(),
            callee: file.clone(),
            site: span(SOURCE, site, site + len),
            definition: span(SOURCE, pos, pos + 5),
            confirmed: false,
        }];
        trace_with_edges(&file, text, &point, &edges, &|_| None, &|_| &edges)
    };
    let trace = read(SOURCE, start, 5);
    let supported = !(virtual_method || duplicate);
    assert_eq!(trace.calls.iter().any(|e| e.confirmed), supported);
    assert_eq!(
        trace
            .sources
            .iter()
            .any(|r| r.kind == "argument:0" && r.span.text == "1"),
        supported
    );
    assert!(
        !read(SOURCE, SOURCE.find("check").unwrap(), 5)
            .calls
            .iter()
            .any(|e| e.confirmed)
    );
    assert!(!read(SOURCE, start, 4).calls.iter().any(|e| e.confirmed));
    assert!(
        !read(&SOURCE.replace("check(1)", "check(2)"), start, 5)
            .calls
            .iter()
            .any(|e| e.confirmed)
    );
    drop(pin);
    assert!(!read(SOURCE, start, 5).calls.iter().any(|e| e.confirmed));
    fs::write(dir.join("0.ast"), b"{}").unwrap();
    assert!(load("s", "c", &source_hash).is_err());
}
#[test]
fn replay_selects_only_exact_overload() {
    exercise(false, false)
}
#[test]
fn virtual_target_stays_unresolved() {
    exercise(true, false)
}
#[test]
fn conflicting_site_stays_unresolved() {
    exercise(false, true)
}
