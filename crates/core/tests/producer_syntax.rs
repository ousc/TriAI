//! TypeScript 5.5 class grammar. Intervals index the UTF-8 source, not UTF-16.
//! Content IDs in this fixture are interned raw bytes or qualified scope paths.
use std::collections::BTreeSet;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const SOURCE: &str = concat!(
    "// 蜜\n",
    "abstract class Base<T> {\n",
    "  abstract read(): T;\n",
    "}\n",
    "class Box extends Base<number> {\n",
    "  read(): number { return 1; }\n",
    "}\n"
);
const BEFORE: &str = "class Box { read(): number { return 0; } }";

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

// Frozen producer output. 1/2 are type declarations, 3/4 the two methods,
// 5 the base reference, 6 its constructed type. Scopes 1/2 belong to Base/Box.
fn syntax() -> Vec<Row> {
    vec![
        row("rangeAt", &[1, 0, 22, 26]),
        row("rangeAt", &[2, 0, 62, 65]),
        row("rangeAt", &[3, 0, 43, 47]),
        row("rangeAt", &[4, 0, 91, 95]),
        row("rangeAt", &[5, 0, 74, 78]),
        row("rangeAt", &[6, 0, 74, 86]),
        row("rangeAt", &[7, 0, 51, 52]),
        row("rangeAt", &[8, 0, 99, 105]),
        row("rangeAt", &[9, 0, 27, 28]),
        row("rangeAt", &[10, 0, 79, 85]),
        row("lexical", &[1, 0, 0]),
        row("lexical", &[2, 0, 0]),
        row("lexical", &[3, 1, 0]),
        row("lexical", &[4, 2, 0]),
        row("lexical", &[5, 0, 1]),
        row("spelling", &[1, 1, 0]),
        row("spelling", &[2, 2, 0]),
        row("spelling", &[3, 3, 1]),
        row("spelling", &[4, 3, 1]),
        row("spelling", &[5, 1, 0]),
        row("scopeFile", &[0, 0]),
        row("scopeFile", &[1, 0]),
        row("scopeFile", &[2, 0]),
        row("bodyScope", &[1, 1]),
        row("bodyScope", &[2, 2]),
        row("declKind", &[1, 3, 1]),
        row("declKind", &[1, 4, 1]),
        row("syntaxChild", &[3, 2, 7]),
        row("syntaxChild", &[4, 2, 8]),
        row("baseClause", &[2, 6]),
        row("headToken", &[6, 5]),
        row("typeArgs", &[6, 10]),
        row("typeParameter", &[1, 9, 0]),
        row("feature", &[3, 0, 1]),
        row("feature", &[3, 2, 2]),
        row("feature", &[4, 0, 3]),
        row("feature", &[4, 1, 4]),
        row("feature", &[4, 2, 5]),
    ]
}

fn slice_matches(facts: &[Row], node: u64, text: &str, offset: usize) -> bool {
    SOURCE.as_bytes().get(offset..offset + text.len()) == Some(text.as_bytes())
        && facts.contains(&row(
            "rangeAt",
            &[node, 0, offset as u64, (offset + text.len()) as u64],
        ))
}

#[test]
fn same_spelling_has_two_owners_and_a_generic_base() {
    let mut facts = syntax();
    for (node, prefix, text) in [
        (1, "class ", "Base"),
        (2, "class ", "Box"),
        (3, "abstract ", "read"),
        (4, "  ", "read"),
        (5, "extends ", "Base"),
        (6, "extends ", "Base<number>"),
        (7, ": ", "T"),
        (8, ": ", "number"),
        (9, "Base<", "T"),
        (10, "Base<", "number"),
    ] {
        let pos = SOURCE.find(&format!("{prefix}{text}")).unwrap() + prefix.len();
        assert!(slice_matches(&facts, node, text, pos), "{node} at {pos}");
    }
    assert!(facts.contains(&row("typeParameter", &[1, 9, 0])));
    assert!(facts.contains(&row("spelling", &[3, 3, 1])));
    assert!(facts.contains(&row("spelling", &[4, 3, 1])));
    for scope in 0..=2 {
        assert!(facts.contains(&row("scopeFile", &[scope, 0])));
    }
    facts.extend([
        row("targetUnit", &[0, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("validTarget", &[0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, SOURCE.len() as u64]),
        row("completeScope", &[0, 5]),
        row("typeDecl", &[1]),
    ]);
    let ids: Vec<_> = facts
        .iter()
        .flat_map(|r| r.1.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let plan = Plan::embedded().unwrap();
    let ev = Evaluator::new(&plan, &ids, &facts, 3_000_000).unwrap();
    for (owner, method, typ, other) in [(1, 3, 7, 4), (2, 4, 8, 3)] {
        assert!(
            ev.member("R07", &[0, owner, method].map(Nat::from))
                .unwrap()
        );
        assert!(
            ev.member("R12", &[0, owner, method].map(Nat::from))
                .unwrap()
        );
        assert!(!ev.member("R12", &[0, owner, other].map(Nat::from)).unwrap());
        assert!(ev.member("R13", &[0, method, typ].map(Nat::from)).unwrap());
    }
    assert!(ev.member("R15", &[0, 2, 1, 10].map(Nat::from)).unwrap());
    let pos = SOURCE.find("read").unwrap();
    let wrong = SOURCE[..pos].chars().count() as u64;
    facts.retain(|r| r != &row("rangeAt", &[3, 0, 43, 47]));
    facts.push(row("rangeAt", &[3, 0, wrong, wrong + 4]));
    assert!(!slice_matches(&facts, 3, "read", pos));
}

#[test]
fn feature_contents_use_the_header_body_and_owner_in_the_source() {
    let mut facts = syntax();
    let content = [
        "",
        "abstract read(): T",
        "Base",
        "read(): number",
        "{ return 1; }",
        "Box",
        "{ return 0; }",
    ];
    let mut expected = vec![];
    for (id, source, owner) in [(3, SOURCE, "Base"), (4, SOURCE, "Box"), (5, BEFORE, "Box")] {
        let block = source
            .split_once(&format!("class {owner}"))
            .unwrap()
            .1
            .split_once('{')
            .unwrap()
            .1
            .trim_start();
        let end = block.find([';', '{']).unwrap();
        let intern = |s: &str| content.iter().position(|v| *v == s).unwrap() as u64;
        expected.push(row("feature", &[id, 0, intern(block[..end].trim_end())]));
        if block.as_bytes()[end] == b'{' {
            expected.push(row(
                "feature",
                &[id, 1, intern(&block[end..=block.find('}').unwrap()])],
            ));
        }
        expected.push(row("feature", &[id, 2, intern(owner)]));
    }
    facts.extend([
        row("feature", &[5, 0, 3]),
        row("feature", &[5, 1, 6]),
        row("feature", &[5, 2, 5]),
        row("declKind", &[0, 5, 1]),
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 1]),
        row("manifestAt", &[1, 2]),
        row("weights", &[0, 1, 1, 1, 2]),
    ]);
    facts.retain(|(name, _)| {
        matches!(
            name.as_str(),
            "feature" | "declKind" | "baseline" | "proposed" | "manifestAt" | "weights"
        )
    });
    let features = |rows: &[Row]| {
        rows.iter()
            .filter(|r| r.0 == "feature")
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(features(&facts), expected);
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=6).map(Nat::from).collect();
    let ev = Evaluator::new(&plan, &ids, &facts, 2_000_000).unwrap();
    assert!(ev.member("R50", &[0, 5, 4].map(Nat::from)).unwrap());
    assert!(!ev.member("R50", &[0, 5, 3].map(Nat::from)).unwrap());
    facts.push(row("feature", &[3, 1, 4]));
    assert!(!expected.contains(facts.last().unwrap()));
}
