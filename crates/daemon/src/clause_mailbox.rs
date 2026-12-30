//! Private, host-selected state. No model output is a filename, source span,
//! shell command or permission. Each response is bound to provider and task.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, &'static str>;
const BAD: &str = "INVALID_REVIEW";
const IO: &str = "REVIEW_UNAVAILABLE";
const LIMIT: usize = 512 * 1024;
fn read(p: &Path) -> Option<Value> {
    let m = fs::symlink_metadata(p).ok()?;
    if !m.is_file() || m.len() > LIMIT as u64 {
        return None;
    }
    serde_json::from_slice(&fs::read(p).ok()?).ok()
}
fn write(p: &Path, data: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(data).map_err(|_| BAD)?;
    if bytes.len() > LIMIT {
        return Err(BAD);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(p.parent().ok_or(IO)?).map_err(|_| IO)?;
    tmp.write_all(&bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| IO)?;
    tmp.persist(p).map_err(|_| IO)?;
    Ok(())
}
// Claims and terminal receipts are immutable even across host processes.
fn once(p: &Path, data: &Value) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(p.parent().ok_or(IO)?).map_err(|_| IO)?;
    f.write_all(data.to_string().as_bytes())
        .and_then(|_| f.as_file().sync_all())
        .map_err(|_| IO)?;
    match f.persist_noclobber(p) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            if read(p).as_ref() == Some(data) {
                Ok(())
            } else {
                Err(BAD)
            }
        }
        Err(_) => Err(IO),
    }
}
fn id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
#[derive(Clone)]
pub struct Grant {
    dir: PathBuf,
    pub model: [u8; 32],
    pub budget: usize,
    pub include_code: bool,
}
impl Grant {
    pub fn open(dir: &Path) -> Option<Self> {
        let v = read(&dir.join("clause-grant.json"))?;
        let provider = v["provider"].as_str()?;
        let name = v["model"].as_str()?;
        let budget = usize::try_from(v["budget"].as_u64()?).ok()?;
        if !matches!(provider, "codex" | "claude")
            || !(1..=100).contains(&budget)
            || name.is_empty()
            || name.len() > 256
        {
            return None;
        }
        let model = Sha256::digest(json!(["clause-acp/1", provider, name]).to_string()).into();
        Some(Self {
            dir: dir.into(),
            model,
            budget,
            include_code: v["includeCode"] == true,
        })
    }
    fn file(&self, kind: &str, input: &str) -> PathBuf {
        let key = Sha256::digest([self.model.as_slice(), input.as_bytes()].concat());
        self.dir.join(format!("clause-{kind}-{key:x}"))
    }
    pub fn active(&self) -> bool {
        Self::open(&self.dir)
            .is_some_and(|g| g.model == self.model && (!self.include_code || g.include_code))
    }
    // Receipt aliases point back to the original immutable attempt. They
    // cannot supply an answer or a model identity of their own.
    fn original(&self, local: &str) -> Option<String> {
        let receipt = read(&self.file("reuse", local))?;
        if receipt["key"] != local {
            return None;
        }
        receipt["input"]
            .as_str()
            .filter(|v| id(v))
            .map(str::to_owned)
    }
    pub fn answer(&self, input: &str) -> Option<Option<usize>> {
        if let Some(claim) = read(&self.file("claim", input)) {
            let token = claim.as_str().filter(|v| id(v))?;
            let receipt = read(&self.file("terminal", token))?;
            return serde_json::from_value(receipt.get(input)?.clone()).ok();
        }
        let data = read(&self.file("answer", input))?;
        if data["input"] != input {
            return None;
        }
        serde_json::from_value(data.get("choice")?.clone()).ok()
    }
    pub fn enqueue(&self, task: &Value) -> Result<()> {
        self.enqueue_ranked(task, 0)
    }
    fn enqueue_ranked(&self, task: &Value, position: usize) -> Result<()> {
        let input = task["input"].as_str().filter(|v| id(v)).ok_or(BAD)?;
        if !self.active() {
            return Err(IO);
        }
        write(
            &self.file("pending", input),
            &json!({"task":task,"position":position}),
        )
    }
    pub fn retire(&self, input: &str) {
        let _ = fs::remove_file(self.file("pending", input));
    }
}
#[allow(clippy::too_many_arguments)]
pub fn dispatch(
    dir: &Path,
    op: &str,
    provider: Option<&str>,
    model: &str,
    budget: usize,
    limit: usize,
    answers: BTreeMap<String, Option<usize>>,
    ids: Vec<String>,
    attempt: Option<&str>,
) -> Result<Value> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = LOCK.lock().map_err(|_| IO)?;
    let config = dir.join("clause-grant.json");
    if op == "configure" && provider.is_none() {
        return match fs::remove_file(config) {
            Ok(()) => Ok(Value::Null),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            _ => Err(IO),
        };
    }
    let provider = provider
        .filter(|p| matches!(*p, "codex" | "claude"))
        .ok_or(BAD)?;
    if model.is_empty() || model.len() > 256 {
        return Err(BAD);
    }
    if matches!(op, "configure" | "configure_joint") {
        if !(1..=100).contains(&budget) {
            return Err(BAD);
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(dir).map_err(|_| IO)?;
        if !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            return Err(IO);
        }
        write(
            &config,
            &json!({"provider":provider,"model":model,"budget":budget,"includeCode":op=="configure_joint"}),
        )?;
        return Ok(Value::Null);
    }
    let identity = Sha256::digest(json!(["clause-acp/1", provider, model]).to_string()).into();
    // Revocation can race cancellation. Only allow closing the exact
    // outstanding attempt, never reading tasks or accepting a choice here.
    if op == "uncertain" {
        let grant = Grant {
            dir: dir.into(),
            model: identity,
            budget: 0,
            include_code: false,
        };
        let token = attempt.filter(|v| id(v)).ok_or(BAD)?;
        if !grant.file("attempt", token).is_file() {
            return Err(BAD);
        }
        let terminal = grant.file("terminal", token);
        if !terminal.exists() {
            once(&terminal, &Value::Null)?;
        }
        return Ok(Value::Null);
    }
    let grant = Grant::open(dir).ok_or(IO)?;
    if grant.model != identity {
        return Err(IO);
    }
    match op {
        "pending" if (1..=6).contains(&limit) => {
            let mut out = Vec::new();
            let mut files = fs::read_dir(dir)
                .map_err(|_| IO)?
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("clause-pending-")
                })
                .map(|e| e.path())
                .collect::<Vec<_>>();
            files.sort();
            for p in files {
                let Some(envelope) = read(&p) else { continue };
                if !p
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() <= 120)
                {
                    continue;
                }
                let task = &envelope["task"];
                let Some(input) = task["input"].as_str().filter(|v| id(v)) else {
                    continue;
                };
                if (!grant.include_code && task["rule"] == "s14.joint/1")
                    || grant.file("pending", input) != p
                    || grant.file("claim", input).exists()
                    || grant.answer(input).is_some()
                {
                    continue;
                }
                out.push((
                    envelope["position"].as_u64().unwrap_or(u64::MAX),
                    task.clone(),
                ));
                out.sort_by_key(|x| x.0);
                out.truncate(limit);
            }
            if !grant.active() {
                return Err(IO);
            }

            Ok(Value::Array(out.into_iter().map(|(_, v)| v).collect()))
        }
        "begin" if (1..=6).contains(&ids.len()) => {
            let mut bounds = BTreeMap::new();
            for input in &ids {
                if !id(input)
                    || grant.answer(input).is_some()
                    || grant.file("claim", input).exists()
                {
                    return Err(BAD);
                }
                let pending = read(&grant.file("pending", input)).ok_or(IO)?;
                let task = &pending["task"];
                if (!grant.include_code && task["rule"] == "s14.joint/1")
                    || task["input"] != *input
                    || bounds
                        .insert(input, task["choices"].as_array().ok_or(BAD)?.len())
                        .is_some()
                {
                    return Err(BAD);
                }
            }
            let nonce = tempfile::NamedTempFile::new_in(dir).map_err(|_| IO)?;
            let token = format!(
                "{:x}",
                Sha256::digest(
                    json!([nonce.path(), bounds, std::time::SystemTime::now()]).to_string()
                )
            );
            once(&grant.file("attempt", &token), &json!(bounds))?;
            for input in ids {
                once(&grant.file("claim", &input), &json!(token))?;
            }
            write(&grant.file("lease", "active"), &json!(token))?;
            Ok(json!(token))
        }
        "save" => {
            let token = attempt.filter(|v| id(v)).ok_or(BAD)?;
            let bounds = read(&grant.file("attempt", token)).ok_or(BAD)?;
            let bounds = bounds.as_object().ok_or(BAD)?;
            let terminal = grant.file("terminal", token);
            if answers.len() != bounds.len() || bounds.is_empty() {
                return Err(BAD);
            }
            for (input, n) in bounds {
                let count = n.as_u64().ok_or(BAD)?;
                if read(&grant.file("claim", input)) != Some(json!(token))
                    || answers
                        .get(input)
                        .ok_or(BAD)?
                        .is_some_and(|i| i as u64 >= count)
                {
                    return Err(BAD);
                }
            }
            // One atomic commit for the whole batch, even after pending tasks have retired.
            once(&terminal, &json!(answers))?;
            Ok(Value::Null)
        }
        _ => Err(BAD),
    }
}

#[cfg(feature = "repository-sync")]
pub mod producer {
    use super::*;
    use std::time::{Duration, Instant};
    use triai_analysis::production::source_inventory::clauses::{Agent, Decision, Discovery, Task};
    use triai_analysis::production::source_inventory::joint::Review;
    pub struct Desktop(pub Grant);

    /// Re-read the desktop authorization for each immutable sync capture.
    /// A change of model also changes the receipt key.
    pub struct Scheduled {
        dir: PathBuf,
        active: Option<Desktop>,
    }
    impl Scheduled {
        pub fn from_host() -> Option<Self> {
            let dir = PathBuf::from(std::env::var_os("TRIAI_CLAUSE_HOST")?);
            dir.is_absolute().then_some(Self { dir, active: None })
        }
    }
    impl Agent for Scheduled {
        fn joint_enabled(&mut self) -> bool {
            self.active = Grant::open(&self.dir).map(Desktop);
            self.active.as_mut().is_some_and(|a| a.joint_enabled())
        }
        fn review_joint(&mut self, tasks: &[(usize, Review)]) -> BTreeMap<String, Decision> {
            self.active
                .as_mut()
                .map(|a| a.review_joint(tasks))
                .unwrap_or_default()
        }
        fn identity(&self) -> [u8; 32] {
            self.active
                .as_ref()
                .map(Agent::identity)
                .unwrap_or_else(|| {
                    triai_analysis::production::source_inventory::clauses::Local.identity()
                })
        }
        fn prepare(
            &mut self,
            d: &Discovery<'_>,
        ) -> std::result::Result<(), triai_core::package::Error> {
            self.active = Grant::open(&self.dir).map(Desktop);
            if let Some(agent) = &mut self.active {
                agent.prepare(d)?
            }
            Ok(())
        }
        fn decide(&mut self, t: &Task<'_>) -> Decision {
            match &mut self.active {
                Some(agent) => agent.decide(t),
                None => triai_analysis::production::source_inventory::clauses::Local.decide(t),
            }
        }
    }
    impl Desktop {
        fn wait(&self, mut pending: Vec<String>, previous: Option<Value>) {
            let lease = self.0.file("lease", "active");
            let start = Instant::now();
            while !pending.is_empty()
                && start.elapsed() < Duration::from_secs(90)
                && self.0.active()
            {
                // A suspended desktop or exhausted daily budget will not
                // acquire a lease. Do not spend a full inference timeout idle.
                let current = read(&lease);
                if current != previous {
                    if let Some(token) = current.as_ref().and_then(Value::as_str) {
                        if read(&self.0.file("terminal", token)) == Some(Value::Null) {
                            break;
                        }
                    }
                } else if start.elapsed() >= Duration::from_secs(10) {
                    break;
                }
                pending.retain(|id| {
                    if self.0.answer(id).is_some() {
                        self.0.retire(id);
                        false
                    } else {
                        true
                    }
                });
                if !pending.is_empty() {
                    std::thread::sleep(Duration::from_millis(300))
                }
            }
            for id in pending {
                self.0.retire(&id)
            }
        }
    }
    impl Agent for Desktop {
        fn joint_enabled(&mut self) -> bool {
            self.0.include_code && self.0.active()
        }
        fn review_joint(&mut self, tasks: &[(usize, Review)]) -> BTreeMap<String, Decision> {
            if tasks.is_empty() || !self.joint_enabled() {
                return BTreeMap::new();
            }
            // Prefer distinct clauses and source guards before another
            // occurrence from the same family. Keep one decision per pair.
            let mut seen = BTreeMap::new();
            let mut chosen = BTreeMap::new();
            let mut results = BTreeMap::new();
            for (_, t) in tasks {
                if let Some(answer) = self.0.answer(&t.input) {
                    results.insert(
                        t.input.clone(),
                        answer.map(Decision::Select).unwrap_or(Decision::Abstain),
                    );
                    continue;
                }
                if self.0.file("claim", &t.input).exists() {
                    continue;
                }
                let f = &t.focus;
                let target = &t.choices[0];
                let round = seen
                    .entry((&f.slot, &f.path, f.line, &target.slot))
                    .or_insert(0usize);
                let guard = target
                    .name
                    .lines()
                    .rev()
                    .take(6)
                    .any(|line| line.contains("if (") || line.contains("if("));
                chosen.insert((!guard, *round, &f.kind, &target.slot, &t.input), t);
                *round += 1;
                if chosen.len() > self.0.budget * 6 {
                    chosen.pop_last();
                }
            }
            let previous = read(&self.0.file("lease", "active"));
            let mut pending = vec![];
            for (n, t) in chosen.into_values().enumerate() {
                if self.0.enqueue_ranked(&json!(t), n).is_ok() {
                    pending.push(t.input.clone())
                }
            }
            self.wait(pending, previous);
            if !self.joint_enabled() {
                return BTreeMap::new();
            }
            for (_, t) in tasks {
                if let Some(answer) = self.0.answer(&t.input) {
                    results.insert(
                        t.input.clone(),
                        answer.map(Decision::Select).unwrap_or(Decision::Abstain),
                    );
                }
            }
            results
        }
        fn identity(&self) -> [u8; 32] {
            self.0.model
        }
        fn prepare(
            &mut self,
            discovery: &Discovery<'_>,
        ) -> std::result::Result<(), triai_core::package::Error> {
            // Fair across chapters and role families, independent of filesystem
            // order. Prefer cross-file subjects within the same round.
            let mut rounds = BTreeMap::new();
            let mut families = BTreeMap::new();
            let mut selected = BTreeMap::new();
            for task in discovery.pending() {
                let task = task?;
                if !task.reviewable
                    || self.0.file("claim", &task.input).exists()
                    || self.0.answer(&task.input).is_some()
                {
                    continue;
                }
                if let Some(id) = self.0.original(&task.decision_key) {
                    if self.0.file("claim", &id).exists()
                        || self.0.answer(&id).is_some()
                        || self.0.file("pending", &id).exists()
                    {
                        continue;
                    }
                }
                let f = task.focus;
                let cross = task.choices.iter().any(|d| d.path != f.path);
                let round = rounds
                    .entry((&f.tree, &f.slot, &f.path, &f.kind, cross))
                    .or_insert(0usize);
                let ordinal = families.entry((*round, !cross, &f.kind)).or_insert(0usize);
                selected.insert(
                    (
                        *round,
                        !cross,
                        *ordinal,
                        &f.kind,
                        &f.path,
                        f.line,
                        &f.blob,
                        f.occurrence,
                    ),
                    task,
                );
                *round += 1;
                *ordinal += 1;
                if selected.len() > self.0.budget * 6 {
                    selected.pop_last();
                }
            }
            let mut pending = Vec::new();
            let lease = self.0.file("lease", "active");
            let previous = read(&lease);
            for (i, task) in selected.into_values().enumerate() {
                if write(
                    &self.0.file("reuse", &task.decision_key),
                    &json!({"key":task.decision_key,"input":task.input}),
                )
                .is_err()
                {
                    continue;
                }
                if self.0.enqueue_ranked(&json!(&task), i).is_ok() {
                    pending.push(task.input)
                }
            }
            self.wait(pending, previous);
            Ok(())
        }
        fn decide(&mut self, task: &Task<'_>) -> Decision {
            let key = task
                .input
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if !self.0.active() {
                return Decision::Unavailable;
            }
            let local = task
                .decision_key()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            match self
                .0
                .answer(&key)
                .or_else(|| self.0.original(&local).and_then(|k| self.0.answer(&k)))
            {
                Some(Some(i)) => Decision::Select(i),
                Some(None) => Decision::Abstain,
                None => Decision::Unavailable,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_order_budget_revoke_and_frozen_choice() {
        let dir = tempfile::tempdir().unwrap();
        let invoke = |op: &str, answers| {
            dispatch(
                dir.path(),
                op,
                Some("codex"),
                "model",
                1,
                1,
                answers,
                vec![],
                None,
            )
        };
        invoke("configure", BTreeMap::new()).unwrap();
        let g = Grant::open(dir.path()).unwrap();
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        for (i, key) in [&a, &b].into_iter().enumerate() {
            g.enqueue_ranked(&json!({"input":key,"choices":[{}]}), i)
                .unwrap()
        }
        assert_eq!(invoke("pending", BTreeMap::new()).unwrap()[0]["input"], a);
        assert!(invoke("save", [(a.clone(), Some(1))].into()).is_err());
        let turn = |op, ids, attempt, answers| {
            dispatch(
                dir.path(),
                op,
                Some("codex"),
                "model",
                1,
                1,
                answers,
                ids,
                attempt,
            )
        };
        let token = turn("begin", vec![a.clone()], None, BTreeMap::new()).unwrap();
        g.retire(&a);
        for _ in 0..2 {
            turn("save", vec![], token.as_str(), [(a.clone(), None)].into()).unwrap();
        }
        assert!(
            turn(
                "save",
                vec![],
                token.as_str(),
                [(a.clone(), Some(0))].into()
            )
            .is_err()
        );
        assert_eq!(g.answer(&a), Some(None));
        assert_eq!(invoke("pending", BTreeMap::new()).unwrap()[0]["input"], b);
        let t = turn("begin", vec![b.clone()], None, BTreeMap::new()).unwrap();
        turn("uncertain", vec![], t.as_str(), BTreeMap::new()).unwrap();
        assert!(turn("save", vec![], t.as_str(), [(b.clone(), Some(0))].into()).is_err());
        assert_eq!(invoke("pending", BTreeMap::new()).unwrap(), json!([]));
        dispatch(
            dir.path(),
            "configure",
            None,
            "",
            0,
            0,
            BTreeMap::new(),
            vec![],
            None,
        )
        .unwrap();
        assert!(invoke("save", [(b, Some(0))].into()).is_err());
        assert!(!g.active());
        turn("uncertain", vec![], t.as_str(), BTreeMap::new()).unwrap();
        assert_eq!(g.answer(&a), Some(None));
    }
}

#[cfg(all(test, feature = "repository-sync"))]
#[test]
fn reuse_only_the_original_decision_across_pins() {
    use triai_analysis::production::source_inventory::{
        Site,
        clauses::{Decision, Discovery},
    };
    let dir = tempfile::tempdir().unwrap();
    dispatch(
        dir.path(),
        "configure",
        Some("codex"),
        "m",
        1,
        1,
        BTreeMap::new(),
        vec![],
        None,
    )
    .unwrap();
    let grant = Grant::open(dir.path()).unwrap();
    let site = |kind: &str, line, name: &str| Site {
        slot: None,
        path: "manual.md".into(),
        kind: kind.into(),
        tree: "v1".into(),
        line,
        name: name.into(),
        blob: "b".repeat(64),
        occurrence: line,
        rule_text: None,
    };
    let mut sites = vec![
        site("heading", 1, "Protocol"),
        site("term", 2, "Protocol"),
        site("condition", 2, "If `Protocol` is missing, fail."),
    ];
    sites.sort();
    let prior = Discovery::new(&sites).pending().next().unwrap().unwrap();
    write(
        &grant.file("reuse", &prior.decision_key),
        &json!({"key":prior.decision_key,"input":prior.input}),
    )
    .unwrap();
    write(
        &grant.file("answer", &prior.input),
        &json!({"input":prior.input,"choice":0}),
    )
    .unwrap();
    let original = prior.input;
    for s in &mut sites {
        s.tree = "v2".into();
    }
    let d = Discovery::new(&sites);
    let request = d.pending().next().unwrap().unwrap();
    assert_ne!(request.input, original);
    assert_eq!(grant.original(&request.decision_key), Some(original));
    let rows = d
        .run(&mut producer::Desktop(grant), &BTreeMap::new())
        .unwrap();
    assert_eq!(rows[0].decision, Decision::Select(0));
    assert!(
        d.check(
            sites.iter().find(|s| s.kind == "condition").unwrap(),
            &rows[0]
        )
        .is_ok()
    );
}
