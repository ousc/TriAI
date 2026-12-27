//! C++20 statement nodes, with separate label identities per function.
//! The frozen tree records destination before source, as written in C++.
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::{
    interpreter::Evaluator,
    package::{Nat, Row},
    plan::Plan,
};

const SOURCE: &str = concat!(
    "struct P { int field; };\n",
    "int run(P* src, bool flag) {\n",
    "  P* dst = src;\n",
    "  if (!flag) goto done;\n",
    "  try { throw 1; } catch (int) { return !flag; }\n",
    "done: return dst->field;\n",
    "}\n",
    "int other() { goto done; done: return 2; }\n"
);

#[derive(Deserialize)]
struct Label<'a> {
    function: &'a str,
    name: &'a str,
    symbol: u64,
    target: u64,
    statement: &'a str,
}
#[derive(Deserialize)]
struct Jump<'a> {
    function: &'a str,
    name: &'a str,
    node: u64,
}
#[derive(Deserialize)]
struct Tree<'a> {
    #[serde(borrow)]
    labels: Vec<Label<'a>>,
    #[serde(borrow)]
    jumps: Vec<Jump<'a>>,
    copy: (u64, &'a str, &'a str),
    condition: (u64, u64, &'a str),
    block: Vec<u64>,
    catches: (u64, &'a str, u64),
}
const TREE: &str = r#"{
  "labels":[
    {"function":"other","name":"done","symbol":2,"target":9,"statement":"return 2;"},
    {"function":"run","name":"done","symbol":1,"target":6,"statement":"return dst->field;"}
  ],
  "jumps":[{"function":"run","name":"done","node":3},{"function":"other","name":"done","node":8}],
  "copy":[1,"dst","src"],"condition":[2,3,"flag"],"block":[1,2,4],"catches":[4,"int",5]
}"#;

fn row(name: &str, args: &[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn archive() -> Vec<Row> {
    let tree: Tree<'_> = serde_json::from_str(TREE).unwrap();
    let mut expected = Vec::new();
    for jump in tree.jumps {
        let label = tree
            .labels
            .iter()
            .find(|l| l.function == jump.function && l.name == jump.name)
            .unwrap();
        let function = SOURCE
            .split_once(&format!("int {}(", jump.function))
            .unwrap()
            .1
            .split("\n}")
            .next()
            .unwrap();
        assert!(function.contains(&format!("goto {};", jump.name)));
        assert!(function.contains(&format!("{}: {}", label.name, label.statement)));
        expected.push(row("jumpTo", &[jump.node, label.symbol]));
        expected.push(row("labelDef", &[label.symbol, label.target]));
    }
    for pair in tree.block.windows(2) {
        expected.push(row("adjacentStmt", pair));
    }
    let (copy, dst, src) = tree.copy;
    let variable = |name| match name {
        "src" => 1,
        "dst" => 2,
        "flag" => 7,
        _ => panic!("unknown variable"),
    };
    assert!(SOURCE.contains(&format!("P* {dst} = {src};")));
    expected.push(row("assignVar", &[copy, variable(src), variable(dst)]));
    let (test, yes, operand) = tree.condition;
    assert!(SOURCE.contains(&format!("if (!{operand}) goto done;")));
    expected.push(row("operandAt", &[test, variable(operand)]));
    expected.push(row("branchArm", &[test, yes]));
    let (throw, ty, catch) = tree.catches;
    assert_eq!(ty, "int");
    assert!(SOURCE.contains("throw 1; } catch (int) { return !flag; }"));
    expected.push(row("operandAt", &[catch, variable("flag")]));
    expected.push(row("handler", &[throw, 3, catch]));
    expected.sort();
    expected
}

fn facts() -> Vec<Row> {
    let mut rows = vec![
        row("adjacentStmt", &[1, 2]),
        row("adjacentStmt", &[2, 4]),
        row("branchArm", &[2, 3]),
        row("jumpTo", &[3, 1]),
        row("jumpTo", &[8, 2]),
        row("labelDef", &[1, 6]),
        row("labelDef", &[2, 9]),
        row("handler", &[4, 3, 5]),
        row("assignVar", &[1, 1, 2]),
        row("operandAt", &[2, 7]),
        row("operandAt", &[5, 7]),
    ];
    rows.sort();
    rows
}

fn solve(rows: &[Row], name: &str, args: &[u64]) -> bool {
    let mut inputs = rows.to_vec();
    inputs.extend([
        row("targetUnit", &[0, 0]),
        row("validTarget", &[0]),
        row("memberOf", &[0, 0]),
        row("buildPath", &[0, 0, 0]),
        row("fileIn", &[0, 0, 0, 0]),
        row("byteSize", &[0, SOURCE.len() as u64]),
        row("fallsThrough", &[1]),
        row("fallsThrough", &[2]),
        row("raises", &[4, 3]),
        row("allocation", &[1, 3]),
        row("operand", &[6, 0, 2, 4]),
        row("pureRole", &[7]),
        row("inputOf", &[0, 7]),
        row("outputOf", &[0, 5]),
    ]);
    for (node, role, text) in [
        (1, 1, "P* dst = src;"),
        (2, 2, "!flag"),
        (3, 6, "goto done;"),
        (4, 4, "throw 1;"),
        (5, 7, "return !flag;"),
        (6, 5, "return dst->field;"),
        (8, 6, "goto done;"),
        (9, 5, "return 2;"),
    ] {
        let lo = if node == 8 {
            SOURCE.rfind(text)
        } else {
            SOURCE.find(text)
        }
        .unwrap() as u64;
        inputs.push(row("rangeAt", &[node, 0, lo, lo + text.len() as u64]));
        inputs.push(row("tokenRole", &[node, role]));
    }
    let plan = Plan::embedded().unwrap();
    let ids: Vec<_> = inputs
        .iter()
        .flat_map(|r| r.1.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let evaluator = Evaluator::new(&plan, &ids, &inputs, 5_000_000).unwrap();
    evaluator.member(name, &row(name, args).1).unwrap()
}

#[test]
fn successors_match_the_lexical_jump_and_exception_targets() {
    let mut rows = facts();
    let expected = archive();
    assert_eq!(rows, expected);
    for (x, y) in [(1, 2), (2, 3), (2, 4), (3, 6), (4, 5), (8, 9)] {
        assert!(solve(&rows, "R22", &[0, x, y]), "{x} -> {y}");
    }
    assert!(!solve(&rows, "R22", &[0, 3, 9]));
    assert!(!solve(&rows, "R22", &[0, 4, 6]));
    let jump = rows
        .iter_mut()
        .find(|r| **r == row("jumpTo", &[3, 1]))
        .unwrap();
    *jump = row("jumpTo", &[3, 2]);
    assert!(!expected.contains(jump));
    assert!(solve(&rows, "R22", &[0, 3, 9]));
    assert!(!solve(&rows, "R22", &[0, 3, 6]));
}

#[test]
fn a_copy_flows_from_rhs_to_lhs_and_a_pure_expression_reads_its_operand() {
    let mut rows = facts();
    assert!(solve(&rows, "R24", &[0, 6, 0, 3, 4]));
    let copy = rows.iter_mut().find(|r| r.0 == "assignVar").unwrap();
    copy.1.swap(1, 2);
    assert!(!archive().contains(copy));
    assert!(!solve(&rows, "R24", &[0, 6, 0, 3, 4]));

    let mut rows = facts();
    assert!(solve(&rows, "R27", &[0, 0, 7, 5]));
    rows.retain(|r| r != &row("operandAt", &[5, 7]));
    assert!(!solve(&rows, "R27", &[0, 0, 7, 5]));
}
