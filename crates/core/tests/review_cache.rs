//! The same membership transitions as lean/Demo.lean. The table-level
//! invalidator can conservatively recompute for an unrelated snapshot.
use triai_core::{
    incremental::{Decision,Footprint,Patch,Projection},
    interpreter::Evaluator,
    package::{Nat,Row},
    plan::Plan,
};

fn r<const N: usize>(name:&str, values:[u64;N])->Row {
    (name.into(), values.map(Nat::from).to_vec())
}

#[test]
fn coverage_membership_and_decision_changes_recompute_cached_rejection() {
    let plan=Plan::embedded().unwrap();
    let coverage=r("completeCandidates",[0,0,0]);
    let first=r("rejected",[0,0]);
    let second=r("rejected",[0,1]);
    let mut db=Projection::new([0,1,2,3].map(Nat::from).to_vec(),vec![
        r("rangeAtDoc",[0,0]),r("releaseNo",[0,0]),r("docRange",[0,0,1]),
        coverage.clone(),r("taskInput",[0,0]),r("candidateItem",[0,0,0]),
        r("candidateAt",[0,0,0,0]),first.clone(),
    ]).unwrap();
    let answer=|p:&Projection| {
        let ev=Evaluator::new(&plan,p.ids(),p.rows(),1_000_000).unwrap();
        ["R68","R69"].map(|name|ev.member(name,&[0,0,0].map(Nat::from)).unwrap())
    };
    let reads=["R68","R69"].map(|name|Footprint::from_atoms([name]).unwrap());
    let mut cached=answer(&db);
    assert_eq!(cached,[true,true]);
    for (remove,insert,want) in [
        (vec![],vec![r("taskInput",[1,0]),r("candidateItem",[1,1,0]),
            r("candidateAt",[1,0,0,1]),r("published",[1,1])],[true,true]),
        (vec![],vec![r("candidateAt",[0,0,0,1])],[true,false]),
        (vec![],vec![second.clone()],[true,true]),
        (vec![coverage.clone()],vec![],[true,false]),
        (vec![],vec![coverage],[true,true]),
        (vec![second],vec![],[true,false]),
        (vec![first],vec![r("published",[0,0])],[false,false]),
    ] {
        let (next,delta)=db.apply(Patch{ids:db.ids().to_vec(),remove,insert}).unwrap();
        let full=answer(&next);
        assert_eq!(full,want);
        for (i,footprint) in reads.iter().enumerate() {
            if delta.decision(footprint,Some(("v","v")))==Decision::Recompute {
                cached[i]=full[i];
            }
        }
        assert_eq!(cached,full);
        db=next;
    }
}
