//! import-body/1 covers exactly one named import into one flat ArkTS file.
//! Only the separate certificate producer can close the lookup for R10.
use super::*;

fn one<'a>(mut rows: impl Iterator<Item = &'a Fact>) -> &'a Fact {
    let row = rows.next().expect("missing grammar observation");
    assert!(rows.next().is_none(), "ambiguous grammar observation");
    row
}

// Reconstruct the identity components used by sync_language, so a syntactically
// identical range from a foreign slot or another revision cannot stand in.
struct Unit {
    tag: String,
    blob: String,
    file: Key,
    scope: Key,
}

impl Unit {
    fn new(target: &Key, slot: Option<&str>, path: &[u8], bytes: &[u8]) -> Self {
        let tag = serde_json::to_string(&(slot, path)).unwrap();
        let blob = key("blob", &digest(bytes)).1;
        let file = ("file".to_owned(), identity_key(&[&tag, &blob]));
        let scope = ("scope".to_owned(), identity_key(&[&target.1, &file.1]));
        Self { tag, blob, file, scope }
    }

    fn anchor(&self, facts: &[Fact], role: &str, span: &Range<usize>) -> Key {
        let row = one(facts.iter().filter(|f| f.name == "rangeAt" && f.span == *span));
        let [Id(pos), Id(file), Scalar(lo), Scalar(hi)] = row.values.as_slice() else {
            panic!("invalid rangeAt")
        };
        assert_eq!(file, &self.file);
        assert_eq!(num(lo)..num(hi), *span);
        let local = identity_key(&["1", &lo.to_string(), &hi.to_string(), role, "0"]);
        assert_eq!(pos.0, "occurrence");
        assert_eq!(pos.1, identity_key(&[&self.tag, &self.blob, &local]));
        pos.clone()
    }
}

pub(super) fn semantics(app: &[Fact], lib: &[Fact], target: &Key) -> (Vec<Fact>, Vec<Fact>) {
    let import = "import { lookup } from './api'";
    let prefix = "export function ";
    let body = "(id: number): number {\n  return ";
    let source = std::str::from_utf8(APP).unwrap();
    let module = std::str::from_utf8(LIB).unwrap();
    assert_eq!(source, format!("{import}\n\n{prefix}resolve{body}lookup(id);\n}}\n"));
    assert_eq!(module, format!("{prefix}lookup{body}id;\n}}\n"));
    assert_eq!(app.len(), 5);
    assert_eq!(lib.len(), 1);
    let root = Unit::new(target, None, b"main.ets", APP);
    let api = Unit::new(target, Some("api"), b"api.ets", LIB);
    assert_ne!(root.scope, api.scope);

    let start = source.find("resolve").unwrap();
    let owner = root.anchor(app, "decl", &(start..start + "resolve".len()));
    let use_at = source.find("lookup(id)").unwrap();
    let call = use_at..use_at + "lookup(id)".len();
    let reference = use_at..use_at + "lookup".len();
    let declaration = prefix.len()..prefix.len() + "lookup".len();
    let site = root.anchor(app, "call", &call);
    let lookup = root.anchor(app, "ref", &reference);
    let decl = api.anchor(lib, "decl", &declaration);
    let name = one(app.iter().filter(|f| f.name == "calleeName"));
    let token = one(app.iter().filter(|f| f.name == "tokenRole"));
    assert_eq!(name.span, reference);
    assert_eq!(token.span, call);
    assert!(matches!(name.values.as_slice(), [Id(s), Id(r)] if s == &site && r == &lookup));
    assert!(matches!(token.values.as_slice(), [Id(s), Scalar(k)] if s == &site && *k == Nat::from(3)));

    // rawName requires a shared spelling and value namespace, a directed
    // scope path and an exported declaration. Do not add a reverse link.
    let spelling = key("name", &source[reference.clone()]);
    assert_eq!(&source[reference.clone()], &module[declaration.clone()]);
    let namespace = key("namespace", "value");
    let app_rows = vec![
        fact("scopeFile", vec![Id(root.scope.clone()), Id(root.file)], 0..APP.len()),
        fact("scopeLink", vec![Id(root.scope.clone()), Scalar(1.into()), Id(api.scope.clone())], 0..import.len()),
        fact("lexical", vec![Id(lookup.clone()), Id(root.scope), Scalar(1.into())], reference.clone()),
        fact("spelling", vec![Id(lookup), Id(spelling.clone()), Id(namespace.clone())], reference),
        fact("enclosing", vec![Id(site), Id(owner)], start..call.end),
    ];
    let lib_rows = vec![
        fact("scopeFile", vec![Id(api.scope.clone()), Id(api.file)], 0..LIB.len()),
        fact("lexical", vec![Id(decl.clone()), Id(api.scope), Scalar(0.into())], declaration.clone()),
        fact("spelling", vec![Id(decl.clone()), Id(spelling), Id(namespace)], declaration.clone()),
        fact("exported", vec![Id(decl.clone())], 0..declaration.end),
        fact("staticMethod", vec![Id(decl)], declaration),
    ];
    (app_rows, lib_rows)
}
