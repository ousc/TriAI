use super::*;
use triai_core::package::{Error, History, ObjectId, identity_key};

#[test]
fn direct_refusal_withdrawal_and_waiting_are_scoped_to_one_manifest() {
    let mut rows = vec![
        row("rangeAtDoc", &[1, 0]),
        row("docRange", &[0, 0, 4]),
        row("taskInput", &[3, 1]),
        row("candidateItem", &[3, 0, 2]),
        row("candidateItem", &[3, 1, 2]),
        row("published", &[0, 0]),
        row("rejected", &[0, 1]),
        row("rejected", &[1, 0]),
        row("rejected", &[1, 1]),
        row("rejected", &[2, 0]),
        row("completeCandidates", &[3, 1, 2]),
    ];
    for snap in 0..=3 {
        rows.push(row("releaseNo", &[snap, snap]));
        if snap != 3 {
            rows.push(row("candidateAt", &[snap, 1, 2, 0]));
            rows.push(row("candidateAt", &[snap, 1, 2, 1]));
        }
    }
    let open = fixture(rows.clone());
    expect(&query(&open), "R69", "[null,1,2]", &[]);
    for snap in 0..=2 {
        rows.push(row("completeCandidates", &[snap, 1, 2]));
    }
    let p = fixture(rows);
    let q = query(&p);
    expect(
        &q,
        "R68",
        "[null,null,2]",
        &[&[0, 1, 2], &[1, 0, 2], &[1, 1, 2], &[2, 0, 2]],
    );
    expect(&q, "R69", "[null,1,2]", &[&[1, 1, 2]]);
}

#[test]
fn task_states_do_not_leak_between_releases_or_tasks() {
    let p = fixture(vec![
        row("pending", &[0, 1]),
        row("finished", &[1, 1]),
        row("failedTask", &[2, 1]),
        row("finished", &[3, 1]),
        row("candidateItem", &[1, 0, 2]),
        row("published", &[3, 0]),
        row("candidateItem", &[2, 1, 2]),
        row("published", &[1, 1]),
        row("finished", &[1, 2]),
    ]);
    let q = query(&p);
    expect(
        &q,
        "R76",
        "[null,1,null]",
        &[&[0, 1, 0], &[1, 1, 1], &[2, 1, 2], &[3, 1, 3]],
    );
    expect(&q, "R76", "[1,2,null]", &[&[1, 2, 3]]);
    expect(&q, "R77", "[null,null]", &[]);
}

fn package(states: &[&str]) -> Vec<u8> {
    let mut p = fixture(states.iter().map(|name| row(name, &[256, 257])).collect());
    p.ids.extend(ids(&[256, 257]));
    p.dictionary = vec![
        (256.into(), "snapshot".into(), identity_key(&["release"])),
        (257.into(), "task".into(), identity_key(&["analysis"])),
    ];
    let object = ObjectId::Name("task-log".into());
    let raw = states.join(",").into_bytes();
    p.sources = p
        .rows
        .iter()
        .map(|r| {
            (
                r.clone(),
                object.clone(),
                0.into(),
                Nat::from(raw.len() as u64),
                "task-log/1".into(),
            )
        })
        .collect();
    p.objects.push((object, raw));
    serde_json::to_vec(&p).unwrap()
}

#[test]
fn conflicting_task_states_never_reach_a_reader() {
    for states in [
        ["pending", "failedTask"],
        ["pending", "finished"],
        ["finished", "failedTask"],
    ] {
        let mut history = History::default();
        assert_eq!(history.accept(&package(&states)), Err(Error::InvalidBase));
        assert_eq!(history.head(), None);
        let valid = history.accept(&package(&states[..1])).unwrap();
        expect(&query(&valid), "R77", "[256,257]", &[]);
        assert_eq!(history.head(), Some("fixture"));
    }
}
