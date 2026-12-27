//! Single-variable counterfactuals in a Lean-compatible core projection.
use serde_json::json;
use triai_core::{
    package::{Nat, Package, Row},
    plan::Plan,
    query::{BoundQuery, Error},
};

fn row(name:&str, args:&[u64]) -> Row {
    (name.into(), args.iter().copied().map(Nat::from).collect())
}

fn empty() -> Package {
    Package::parse(br#"{"schema":"triai/1","release":"p","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap()
}

fn probe(name:&str, params:&[u64], rows:Vec<Row>) -> bool {
    let mut p = empty();
    p.rows = rows;
    let plan = Plan::embedded().unwrap();
    let q = BoundQuery::new("p",Some(&p),&plan,2_000_000).unwrap();
    let mut atom = vec![json!("atom"), json!(name)];
    atom.extend(params.iter().map(|v| json!(v)));
    q.ask(&serde_json::to_string(&atom).unwrap()).unwrap()
}

#[test]
fn names_and_equal_routes_cannot_bridge_deployments() {
    for deploy in [0,1] {
        let rows = vec![
            row("annotation",&[0,0]),row("annotation",&[1,1]),
            row("protocolTag",&[0,2,0]),row("protocolTag",&[1,2,1]),
            row("descriptor",&[2,3,4,0,0]),row("endpointSpec",&[0,3,4,0,0]),
            row("endpointSpec",&[1,3,4,0,0]),row("emits",&[0,2]),row("accepts",&[1,2]),
            row("inDeployment",&[2,deploy]),row("route",&[0,2,0,1,3]),row("gateValue",&[3,2,1]),
        ];
        assert_eq!(probe("R33",&[0,1,2],rows), deploy == 0);
    }
}

#[test]
fn adjacent_bytes_and_distinct_abis() {
    for start in [1,2] {
        let rows = vec![row("inDeployment",&[0,1]),row("regionOwner",&[0,1,2]),
                        row("writeRegion",&[2,1,2,0,2,0]),row("readRegion",&[3,1,2,start,3,0])];
        assert_eq!(probe("R33",&[2,3,0],rows),start == 1);
    }
    for abi in [1,2] {
        let rows = vec![row("foreignSig",&[0,3,1,2,4]),row("loaded",&[1,0,2]),
                        row("exportSig",&[2,3,abi,2,4]),row("debugOrigin",&[2,3,4])];
        assert_eq!(probe("R31",&[1,0,4],rows),abi == 1);
    }
}

#[test]
fn nested_witnesses_and_error_order() {
    let plan = Plan::embedded().unwrap();
    let mut p = empty();
    p.rows = vec![row("treeOf",&[1,2]),row("refAt",&[0,0,0,1])];
    assert!(matches!(BoundQuery::new("missing",Some(&p),&plan,0),Err(Error::NoRelease)));
    let q = BoundQuery::new("p",Some(&p),&plan,100_000).unwrap();
    assert!(q.ask(r#"["witness",["witness",["atom","R01",["var",1],0,["var",0]]]]"#).unwrap());
    assert!(!q.ask(r#"["witness",["witness",["atom","R01",["var",0],0,["var",0]]]]"#).unwrap());
    assert!(!q.ask(r#"["atom","R01",0,0,999]"#).unwrap());
    assert!(q.select("R01","[0,0,999]").unwrap().is_empty());
    for query in [r#"["witness",["atom","R01",["var",1],0,0]]"#,r#"["atom","R01",0]"#] {
        assert_eq!(q.ask(query), Err(Error::BadQuery));
    }
    assert_eq!(q.select("R01","[0]"), Err(Error::BadQuery));
}

#[test]
fn review_conflict_is_a_logic_boundary_not_a_publishable_state() {
    let rows = vec![row("candidateAt",&[0,1,2,3]),row("taskInput",&[4,1]),row("candidateItem",&[4,3,2]),
                    row("rejected",&[0,3]),row("rangeAtDoc",&[1,4]),row("docRange",&[4,0,2]),
                    row("completeCandidates",&[0,1,2]),row("releaseNo",&[0,1])];
    for conflict in [false,true] {
        let mut case = rows.clone();
        if conflict { case.push(row("published",&[0,3])); }
        assert_eq!(probe("R68",&[0,3,2],case.clone()), !conflict);
        assert_eq!(probe("R69",&[0,1,2],case), !conflict);
    }
}
