//! Frozen per-line analyzer report. Offset checks use byte positions in the
//! original UTF-8, and IDs are local to this logical fixture.
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const VERSION: &str = "visibility/2";
const REPORT: &str = "module 接口\nparent 0 1\nimport 0 2\npublic_dependency 0 1\npublic 3\nprivate 4\npure 2\nuse 0 5\nuse 1 6\n";

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn project(line: &str) -> Option<Row> {
    let (kind, raw) = line.split_once(' ')?;
    if matches!(kind, "module" | "private") {
        return None;
    }
    let values: Vec<u64> = raw.split_whitespace().map(|n| n.parse().unwrap()).collect();
    Some(match (kind, values.as_slice()) {
        ("parent", [a, b]) => row("scopeLink", &[*a, 0, *b]),
        ("import", [a, b]) => row("scopeLink", &[*a, 1, *b]),
        ("public_dependency", [_, _]) => row("exposed", &values),
        ("public", [_]) => row("exported", &values),
        ("pure", [_]) => row("pureRole", &values),
        ("use", [_, _]) => row("occurrenceKey", &values),
        _ => panic!("invalid fixture record"),
    })
}

#[test]
fn match_every_visibility_row_to_a_revision_and_report_span() {
    let lines: Vec<_> = REPORT.lines().collect();
    let output = [
        (row("scopeLink", &[0, 0, 1]), 1),
        (row("scopeLink", &[0, 1, 2]), 2),
        (row("exposed", &[0, 1]), 3),
        (row("exported", &[3]), 4),
        (row("pureRole", &[2]), 6),
        (row("occurrenceKey", &[0, 5]), 7),
        (row("occurrenceKey", &[1, 6]), 8),
    ];
    let check = |fact: &Row, version: &str, start: usize, end: usize| {
        version == VERSION && REPORT.get(start..end).and_then(project).as_ref() == Some(fact)
    };
    for (fact, line) in &output {
        let start = lines[..*line].iter().map(|s| s.len() + 1).sum::<usize>();
        let end = start + lines[*line].len();
        assert!(check(fact, VERSION, start, end));
        assert!(!check(fact, "visibility/1", start, end));
    }
    assert_eq!(REPORT.lines().filter_map(project).count(), output.len());
    let old_id = row("occurrenceKey", &[1, 5]);
    let private = row("exported", &[4]);
    for (line, fact) in [("use 1 6", &old_id), ("private 4", &private)] {
        let start = REPORT.find(line).unwrap();
        assert!(!check(fact, VERSION, start, start + line.len()));
    }
    let mut facts: Vec<_> = output.into_iter().map(|(r, _)| r).collect();
    facts.extend([
        row("validTarget", &[0]),
        row("targetUnit", &[0, 0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, 1]),
        row("scopeFile", &[0, 0]),
        row("lexical", &[5, 0, 1]),
        row("lexical", &[3, 2, 0]),
        row("lexical", &[4, 2, 0]),
        row("completeScope", &[0, 5]),
        row("rootModule", &[0, 0]),
        row("requires", &[0, 0, 1]),
        row("picked", &[0, 0, 1]),
        row("packageRepo", &[1, 1]),
        row("treeOf", &[1, 0]),
        row("refAt", &[0, 0, 1, 1]),
        row("inputOf", &[0, 3]),
        row("outputOf", &[0, 4]),
        row("tokenRole", &[4, 2]),
        row("operandAt", &[4, 3]),
        row("baseline", &[0, 0]),
        row("proposed", &[0, 1]),
        row("manifestAt", &[0, 0]),
        row("manifestAt", &[1, 1]),
        row("completeOccurrenceMap", &[0]),
    ]);
    for id in 3..=5 {
        facts.extend([row("rangeAt", &[id, 0, 0, 1]), row("spelling", &[id, 0, 0])]);
    }
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = (0..=6).map(Nat::from).collect();
    let ev = Evaluator::new(&plan, &ids, &facts, 5_000_000).unwrap();
    for (name, args, want) in [
        ("R06", &[0, 1][..], true),
        ("R08", &[0, 0, 1], true),
        ("R08", &[0, 0, 2], true),
        ("R09", &[0, 5, 3], true),
        ("R09", &[0, 5, 4], false),
        ("R27", &[0, 0, 3, 4], true),
        ("R70", &[0, 5], true),
    ] {
        assert_eq!(ev.member(name, &row(name, args).1), Ok(want), "{name}");
    }
    facts.push(private);
    let corrupted = Evaluator::new(&plan, &ids, &facts, 5_000_000).unwrap();
    assert!(corrupted.member("R09", &row("R09", &[0, 5, 4]).1).unwrap());
    assert!(!corrupted.member("R70", &row("R70", &[0, 5]).1).unwrap());
}
