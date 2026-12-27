//! Test-only binding for the two closed, single-file examples. The parser
//! supplies every position. A separate producer owns scope completeness.
use super::*;

fn one<'a>(facts: &'a [Fact], table: &str) -> &'a Fact {
    let mut matches = facts.iter().filter(|f| f.name == table);
    let row = matches.next().expect("missing syntax anchor");
    assert!(matches.next().is_none(), "ambiguous {table} anchor");
    row
}

pub(super) fn reference(facts: &[Fact]) -> Key {
    let name = one(facts, "calleeName");
    assert_eq!(name.values.len(), 2);
    let reference = id(name, 1);
    assert_ne!(reference, id(name, 0), "the call and its name are distinct");
    reference
}

pub(super) fn semantics(bytes: &[u8], facts: &[Fact], target: &Key) -> Vec<Fact> {
    // Check the whole body as well as the fixture identity. Edits introducing
    // imports, shadowing, overloads or a new call must invalidate this adapter.
    let text = std::str::from_utf8(bytes).unwrap();
    let (header, signature, body, end) = if bytes == APP {
        (
            "package atlas\n\n// 同一份知识快照\n",
            "func ",
            "(id: Int64): Int64 {\n    return ",
            "\n}\n",
        )
    } else {
        assert_eq!(bytes, LIB);
        (
            "// 同一份知识快照\n",
            "export function ",
            "(id: number): number {\n  return ",
            ";\n}\n",
        )
    };
    assert_eq!(
        text,
        format!("{header}{signature}lookup{body}id{end}\n{signature}resolve{body}lookup(id){end}")
    );
    let decl_start = header.len() + signature.len();
    let owner_start = text.find("resolve").unwrap();
    let call_start = text.find("lookup(id)").unwrap();
    let declaration = decl_start..decl_start + "lookup".len();
    let owner = owner_start..owner_start + "resolve".len();
    let call = call_start..call_start + "lookup(id)".len();
    let name = call_start..call_start + "lookup".len();

    let callee = one(facts, "calleeName");
    let token = one(facts, "tokenRole");
    let site = id(callee, 0);
    let lookup = reference(facts);
    assert_eq!(facts.len(), 6);
    assert_eq!(callee.span, name);
    assert_eq!(token.span, call);
    assert_eq!(id(token, 0), site);
    assert!(matches!(token.values.as_slice(), [Id(_), Scalar(role)] if *role == Nat::from(3)));

    // sync_language qualifies each occurrence by its unit and source blob.
    // Check the roles too: an identical spelling at a different byte range
    // cannot serve as the declaration.
    let file = id(facts.iter().find(|f| f.name == "rangeAt").unwrap(), 1);
    assert_eq!(file.0, "file");
    let fields: Vec<String> = serde_json::from_str(&file.1).unwrap();
    let [unit, blob] = fields.as_slice() else {
        panic!("invalid file identity")
    };
    assert_eq!(blob, &key("blob", &digest(bytes)).1);
    let anchor = |span: &Range<usize>, role: &str| {
        let mut rows = facts
            .iter()
            .filter(|f| f.name == "rangeAt" && f.span == *span);
        let row = rows.next().expect("missing parser range");
        assert!(rows.next().is_none());
        assert_eq!(id(row, 1), file);
        let [Id(pos), Id(_), Scalar(lo), Scalar(hi)] = row.values.as_slice() else {
            panic!("invalid rangeAt")
        };
        assert_eq!(num(lo), span.start);
        assert_eq!(num(hi), span.end);
        let local = identity_key(&["1", &lo.to_string(), &hi.to_string(), role, "0"]);
        assert_eq!(pos.0, "occurrence");
        assert_eq!(pos.1, identity_key(&[unit, blob, &local]));
        pos.clone()
    };
    let decl = anchor(&declaration, "decl");
    anchor(&owner, "decl");
    assert_eq!(site, anchor(&call, "call"));
    assert_eq!(lookup, anchor(&name, "ref"));

    // R09 matches the name in this file only. R10 additionally requires
    // completeScope(target, reference), never completeScope(target, site).
    let scope = ("scope".to_owned(), identity_key(&[&target.1, &file.1]));
    let spelling = key("name", &text[name.clone()]);
    let mut rows = Vec::new();
    for (position, role, span) in [(&lookup, 1u64, name), (&decl, 0, declaration.clone())] {
        rows.push(fact(
            "lexical",
            vec![Id(position.clone()), Id(scope.clone()), Scalar(role.into())],
            span.clone(),
        ));
        rows.push(fact(
            "spelling",
            vec![
                Id(position.clone()),
                Id(spelling.clone()),
                Id(key("namespace", "value")),
            ],
            span,
        ));
    }
    rows.push(fact("staticMethod", vec![Id(decl)], declaration));
    rows
}
