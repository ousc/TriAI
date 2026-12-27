//! Archive-local IDs. Link 0 belongs to revision 0, link 1 to revision 1.
//! The call in the fenced virtual file is distinct from identical prose.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

const MANUALS: [&str; 2] = [
    "# Open\r\n[go](#Open)\r\n",
    "# Open\r\n[go](#Open)\r\n## Open\r\n说明 f()\r\n```rs\r\nf()\r\n```\r\n",
];
const ENDPOINT: &str = "@Emit(open)\nfn f() {}";

fn observed() -> Vec<Row> {
    vec![
        row("rangeAtDoc", &[0, 0]),
        row("rangeAtDoc", &[1, 1]),
        row("rangeAtDoc", &[2, 1]),
        row("sectionAnchor", &[0, 0, 0]),
        row("sectionAnchor", &[1, 0, 1]),
        row("sectionAnchor", &[1, 0, 2]),
        row("textRef", &[0, 0]),
        row("textRef", &[1, 1]),
        row("linkToken", &[0, 0]),
        row("linkToken", &[1, 0]),
        row("exampleSite", &[2, 3]),
        row("annotation", &[1, 2]),
    ]
}

#[test]
fn archived_source_offsets_disambiguate_identical_tokens() {
    // Header and section identity are fixed by source order across the archive.
    let mut expected = Vec::new();
    let mut section = 0;
    for (revision, text) in MANUALS.iter().enumerate() {
        let doc = revision as u64;
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let original = &text.as_bytes()[offset..offset + line.len()];
            assert_eq!(original, line.as_bytes());
            if line.starts_with('#') {
                let title = line.trim_start_matches('#').trim();
                assert_eq!(title, "Open");
                expected.push(row("rangeAtDoc", &[section, doc]));
                expected.push(row("sectionAnchor", &[doc, 0, section]));
                section += 1;
            } else if let Some((_, anchor)) = line.trim().split_once("](#") {
                assert_eq!(anchor, "Open)");
                expected.push(row("textRef", &[section - 1, doc]));
                expected.push(row("linkToken", &[doc, 0]));
            }
            offset += line.len();
        }
    }
    let source = MANUALS[1];
    let first = source.find("f()").unwrap();
    let code = source.find("```rs\r\n").unwrap() + "```rs\r\n".len();
    let end = source.rfind("\r\n```").unwrap();
    let locations = [(first, 4), (code, 3)];
    let inside: Vec<_> = locations
        .iter()
        .filter(|(pos, _)| {
            assert_eq!(&source[*pos..*pos + 3], "f()");
            (code..end).contains(pos)
        })
        .collect();
    assert_eq!(inside.len(), 1);
    expected.push(row("exampleSite", &[section - 1, inside[0].1]));
    assert_eq!(ENDPOINT.lines().next(), Some("@Emit(open)"));
    expected.push(row("annotation", &[1, 2]));
    expected.sort();
    let mut rows = observed();
    rows.sort();
    assert_eq!(rows, expected);
    for (from, to) in [
        (row("rangeAtDoc", &[1, 1]), row("rangeAtDoc", &[1, 0])),
        (row("exampleSite", &[2, 3]), row("exampleSite", &[2, 4])),
        (row("annotation", &[1, 2]), row("annotation", &[1, 3])),
    ] {
        let mut altered = rows.clone();
        *altered.iter_mut().find(|r| **r == from).unwrap() = to;
        altered.sort();
        assert_ne!(altered, expected);
    }
}

#[test]
fn only_unique_local_anchor_and_fenced_call_resolve() {
    let mut rows = observed();
    rows.extend([
        row("releaseNo", &[0, 0]),
        row("releaseNo", &[1, 1]),
        row("docRange", &[0, 0, 1]),
        row("docRange", &[1, 1, 2]),
        row("protocolTag", &[2, 0, 1]),
        // Virtual file 0 contains f(). Its compile context exposes static f as slot 1.
        row("validTarget", &[1]),
        row("targetUnit", &[1, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 3]),
        row("rangeAt", &[3, 0, 0, 3]),
        row("tokenRole", &[3, 3]),
        row("enclosing", &[3, 0]),
        row("calleeName", &[3, 2]),
        row("rangeAt", &[2, 0, 0, 1]),
        row("lexical", &[2, 0, 1]),
        row("spelling", &[2, 0, 0]),
        row("completeScope", &[1, 2]),
        row("fileIn", &[0, 1, 1, 1]),
        row("byteSize", &[1, 1]),
        row("rangeAt", &[1, 1, 0, 1]),
        row("memberOf", &[0, 1]),
        row("buildPath", &[0, 1, 1]),
        row("lexical", &[1, 0, 0]),
        row("spelling", &[1, 0, 0]),
        row("staticMethod", &[1]),
    ]);
    let plan = Plan::embedded().unwrap();
    let ids = (0..=4).map(Nat::from).collect::<Vec<_>>();
    let eval = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
    for (name, args, want) in [
        ("R29", [1, 0, 1], true),
        ("R29", [1, 0, 0], false),
        ("R56", [0, 0, 0], true),
        ("R56", [1, 0, 0], false),
        ("R56", [1, 1, 1], false),
        ("R56", [1, 1, 2], false),
        ("R57", [1, 2, 1], true),
        ("R57", [0, 2, 1], false),
    ] {
        assert_eq!(
            eval.member(name, &row(name, &args).1),
            Ok(want),
            "{name}{args:?}"
        );
    }
    rows.retain(|r| r.0 != "exampleSite");
    rows.push(row("exampleSite", &[2, 4]));
    let prose = Evaluator::new(&plan, &ids, &rows, 5_000_000).unwrap();
    assert_eq!(prose.member("R57", &row("R57", &[1, 2, 1]).1), Ok(false));
}
