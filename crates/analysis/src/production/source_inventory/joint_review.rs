//! The two endpoints, their context and the allowed decisions come from the
//! verified host. A model vote is never a static fact or a tool permission.
use super::{Endpoint, Proposal, *};
use clauses::{Decision, Receipt};

pub const RULE: &str = "s14.joint/1";
#[derive(Serialize, Clone)]
pub struct Excerpt {
    pub slot: Option<String>,
    pub path: String,
    pub line: usize,
    pub name: String,
    pub kind: String,
}
#[derive(Serialize, Clone)]
pub struct Review {
    pub input: String,
    pub rule: &'static str,
    pub focus: Excerpt,
    pub choices: [Excerpt; 2],
    pub definitions: [Vec<Excerpt>; 2],
    #[serde(skip)]
    pub(super) key: Id,
    #[serde(skip)]
    pub(super) trace: Id,
}
fn excerpt(e: &Endpoint, kind: &str, lines: &[&str], before: usize) -> Option<Excerpt> {
    let first = (e.start - 1).saturating_sub(before);
    let last = e.end;
    if last - first > 32 || lines[first..last].iter().map(|s| s.len()).sum::<usize>() > 6500 {
        return None;
    }
    let text = lines[first..last]
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}: {s}", first + i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    Some(Excerpt {
        slot: e.slot.clone(),
        path: e.path.clone(),
        line: e.end,
        name: text,
        kind: kind.into(),
    })
}
impl Review {
    pub(super) fn new(p: &Proposal, a: &[&str], b: &[&str]) -> Option<Self> {
        let focus = excerpt(&p.from, &p.kind, a, 2)?;
        let target = excerpt(&p.to, "实现位置", b, 23)?;
        // Pin the complete source blobs. Unrelated commit changes can reuse a
        // decision, but the published trace binds the currently approved trees.
        let key = fingerprint((
            RULE,
            &p.kind,
            &focus,
            &target,
            &p.from.blob,
            &p.to.blob,
            p.from.start,
            p.to.start,
        ));
        let trace = fingerprint((RULE, p, key));
        let input = key.iter().map(|b| format!("{b:02x}")).collect();
        let dispute = Excerpt {
            kind: "反证".into(),
            name: String::new(),
            ..target.clone()
        };
        Some(Self {
            input,
            rule: RULE,
            focus,
            choices: [target, dispute],
            definitions: [vec![], vec![]],
            key,
            trace,
        })
    }
}
pub(super) fn freeze(tasks: &[(usize, Review)], agent: &mut dyn clauses::Agent) -> Vec<Receipt> {
    let decisions = agent.review_joint(tasks);
    let model = agent.identity();
    tasks
        .iter()
        .filter_map(|(_, t)| {
            let decision = decisions.get(&t.input)?.clone();
            matches!(decision, Decision::Select(0 | 1) | Decision::Abstain).then_some(Receipt {
                input: t.key,
                trace: t.trace,
                model,
                decision,
                reuse: None,
            })
        })
        .collect()
}
pub(super) fn apply(
    rows: &mut [Finding],
    tasks: &[(usize, Review)],
    answers: &[Receipt],
) -> Result<(), Error> {
    let mut remaining = answers.iter().peekable();
    for (i, t) in tasks {
        let Some(r) = remaining.next_if(|r| r.input == t.key) else {
            continue;
        };
        if r.trace != t.trace || r.reuse.is_some() || r.model != answers[0].model {
            return Err(Error::BadSource);
        }
        let row = &mut rows[*i];
        row.status = match r.decision {
            Decision::Select(0) => "agent_supported",
            Decision::Select(1) => "agent_disputed",
            Decision::Abstain => "unknown",
            _ => return Err(Error::BadSource),
        }
        .into();
        row.trace = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(RULE, r)).map_err(|_| Error::BadSource)?)
        );
    }
    if remaining.next().is_some() {
        return Err(Error::BadSource);
    }
    Ok(())
}

#[test]
fn joint_vote_is_frozen_and_scoped_to_both_blobs() {
    let endpoint = |path: &str, slot: Option<&str>| Endpoint {
        tree: "commit-1".into(),
        slot: slot.map(str::to_owned),
        path: path.into(),
        blob: path.into(),
        start: 1,
        end: 1,
    };
    let mut p = Proposal {
        kind: "约束诊断".into(),
        from: endpoint("guide.md", None),
        to: endpoint("guard.cpp", Some("compiler")),
    };
    let make = |p: &Proposal| {
        Review::new(
            p,
            &["Only local items are allowed."],
            &["if (!local) error();"],
        )
        .unwrap()
    };
    let t = make(&p);
    let r = Receipt {
        input: t.key,
        trace: t.trace,
        model: [9; 32],
        decision: Decision::Select(0),
        reuse: None,
    };
    let mut rows = [Finding {
        from: "source".into(),
        line: 1,
        target_line: Some(1),
        kind: "diagnostic_guard".into(),
        status: "candidate".into(),
        to: Some("target".into()),
        trace: "initial".into(),
    }];
    apply(&mut rows, &[(0, t.clone())], std::slice::from_ref(&r)).unwrap();
    assert_eq!(rows[0].status, "agent_supported");
    p.to.tree = "commit-2".into();
    let same = make(&p);
    assert_eq!(same.key, t.key);
    assert!(apply(&mut rows, &[(0, same)], std::slice::from_ref(&r)).is_err());
    p.to.blob = "changed".into();
    assert_ne!(make(&p).key, t.key);
    p.to.blob = "guard.cpp".into();
    p.from.blob = "changed".into();
    assert_ne!(make(&p).key, t.key);
}

#[test]
fn joint_vote_auto_discovers_and_replays_from_real_git_blobs() {
    use crate::{
        git::repository::{Registry, tests::Fixture},
        workspace::{
            capture::File,
            sync::{Mode, Plan},
            sync_build::{Builder, FileSizes},
        },
    };
    use triai_core::{
        package::History,
        workspace::{Inputs, Mount, Selection},
    };
    struct Probe;
    impl clauses::Agent for Probe {
        fn identity(&self) -> Id {
            [7; 32]
        }
        fn joint_enabled(&mut self) -> bool {
            true
        }
        fn review_joint(&mut self, tasks: &[(usize, Review)]) -> BTreeMap<String, Decision> {
            assert_eq!(tasks.len(), 1);
            let t = &tasks[0].1;
            assert_eq!(t.rule, RULE);
            assert!(t.focus.name.contains("Widget"));
            assert!(t.choices[0].name.contains("isComplete"));
            [(t.input.clone(), Decision::Select(1))].into()
        }
        fn decide(&mut self, _: &clauses::Task<'_>) -> Decision {
            Decision::Abstain
        }
    }
    let mut registry = Registry::default();
    let docs = Fixture::new();
    let code = Fixture::new();
    let mut files = vec![];
    for (repo, slot, dir, path, text) in [
        (
            "guide",
            None,
            &docs,
            "rules.md",
            "A `Widget` must only accept complete input.",
        ),
        (
            "impl",
            Some("impl"),
            &code,
            "checks.cpp",
            "if (!isComplete(widget)) {\n diag.Diagnose(node, DiagKind::widget_incomplete_input, loc);\n}",
        ),
    ] {
        std::fs::write(dir.0.join(path), text).unwrap();
        dir.git(&["add", path]);
        dir.git(&["commit", "-qm", "example"]);
        registry.grant(repo, &dir.0).unwrap();
        files.push(File {
            slot: slot.map(str::to_owned),
            path: path.as_bytes().to_vec(),
        });
    }
    let mount = |name: &str| Mount {
        repository: name.to_string(),
        selection: Selection::Branch("main".into()),
    };
    let inputs = Inputs {
        workspace: "w".into(),
        root: mount("guide"),
        dependencies: [("impl".into(), mount("impl"))].into(),
        configuration: b"debug".to_vec(),
        coverage: b"src".to_vec(),
        producer: "git".into(),
    };
    let plan = Plan {
        id: "tracking".into(),
        generation: 1,
        snapshot: inputs.resolve(|m| registry.resolve(m).ok()).unwrap(),
        previous: None,
        mode: Mode::Initial,
    };
    let mut builder = Builder::new(FileSizes::new(files)).with_clause_agent(Probe);
    let p = builder
        .build(&plan, &registry, &History::default(), "example", &|| false)
        .unwrap();
    drop(registry);
    drop(docs);
    drop(code);
    read(&p).unwrap();
    assert_eq!(approved_findings(&p).unwrap()[0].status, "agent_disputed");
    coverage::audit(&p).unwrap();
}
