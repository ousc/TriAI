//! Private timing sidecar for the endpoints in a successful trace page.
//! Only the independently approved recorder supplies a common clock domain,
//! process, thread and nanosecond offsets. No time comparison establishes a
//! link. No new honey handle is issued here.
use super::{BUDGET, Deserialize, Digest, Nat, PathBuf, Sha256, Value, hex, json, package, read, stamp};
use std::{collections::BTreeMap, sync::Mutex};
use triai_core::{interpreter::Evaluator, plan::Plan};
mod coverage;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    workspace: String, release: String, package_sha256: String, packages: Vec<PathBuf>,
    run: String, send: String, timings: PathBuf, timings_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    workspace: String, release: String, package_sha256: String, run: String,
    deployment: String, generation: String, events: Vec<Event>,
    #[serde(default)]
    windows: Vec<coverage::Window>,
    #[serde(default)]
    parents: Vec<coverage::Parent>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: String, instance: String, attempt: String, process: String, thread: String,
    clock: String, start: String, end: String,
}

fn number(s: &str) -> Option<Nat> {
    if s.len() > 128 { return None; }
    let value: Nat = serde_json::from_str(s).ok()?;
    (value.to_string() == s).then_some(value)
}

fn label(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= 128 && !s.chars().any(char::is_control)
}

pub(crate) fn enrich_trace(frame: &Value, mut reply: Value) -> Value {
    if frame["op"] == "trace" && frame["id"] == reply["id"] && reply.get("error").is_none() {
        if let Some(attachment) = project(&frame["args"], &reply["result"]) {
            reply["timeline"] = attachment;
        }
    }
    reply
}

fn project(args: &Value, result: &Value) -> Option<Value> {
    let items = result["items"].as_array()?;
    if items.len() > 256 { return None; }
    // Bound archive replay independently of the socket's read lock, which
    // was released before the optional projection started.
    static REPLAY: Mutex<()> = Mutex::new(());
    let _guard = REPLAY.try_lock().ok()?;
    let raw = std::env::var("TRIAI_TIMELINE_HOST").ok()?;
    if raw.len() > 65536 || !raw.trim_start().starts_with('{') { return None; }
    let grant: Grant = serde_json::from_str(&raw).ok()?;
    if args["workspace"] != grant.workspace || args["release"] != grant.release
        || result["workspace"] != grant.workspace || result["release"] != grant.release
        || args["run"] != grant.run || args["send"] != grant.send
        || !hex(&grant.timings_sha256) || !hex(&grant.package_sha256) { return None; }
    let policy = PathBuf::from(std::env::var_os("TRIAI_STORE")?).join("policy.json");
    let active = || stamp(&policy, &grant.workspace, &grant.release, &grant.package_sha256);
    let before = active().ok()?;
    let bytes = read(&grant.timings, 2 * 1024 * 1024).ok()?;
    if format!("{:x}", Sha256::digest(&bytes)) != grant.timings_sha256 { return None; }
    let recording: Recording = serde_json::from_slice(&bytes).ok()?;
    if recording.workspace != grant.workspace || recording.release != grant.release
        || recording.run != grant.run || recording.package_sha256 != grant.package_sha256
        || !label(&recording.deployment) || !label(&recording.generation)
        || recording.events.len() > 8192 { return None; }
    let mut events = BTreeMap::new();
    for event in &recording.events {
        if !label(&event.process) || !label(&event.thread) || !label(&event.clock)
            || number(&event.start)? > number(&event.end)?
            || events.insert(number(&event.id)?, event).is_some() { return None; }
    }
    let run = number(&grant.run)?;
    let send = number(&grant.send)?;
    let p = package(&grant.packages, &grant.release, &grant.package_sha256, &|| Ok(())).ok()?;
    let plan = Plan::embedded().ok()?;
    let eval = Evaluator::new(&plan, &p.ids, &p.rows, BUDGET).ok()?;
    let mut observed = BTreeMap::new();
    for (name, fields) in &p.rows {
        if name != "eventRow" { continue; }
        let [batch, id, attempt, instance, stage] = fields.as_slice() else { return None };
        if events.contains_key(id) && (*batch != run || observed.insert(id, (attempt, instance, stage)).is_some()) {
            return None;
        }
    }
    let matches = |id: &Nat, event: &Event, stage: u64| -> Option<bool> {
        let &(attempt, instance, code) = observed.get(id)?;
        Some(*attempt == number(&event.attempt)? && *instance == number(&event.instance)?
            && *code == Nat::from(stage)
            && eval.member("R34", &[id.clone(), Nat::from(0), instance.clone()]).ok()?)
    };
    let windows = coverage::states(&eval, &run, &recording.windows)?;
    let origin = events.get(&send).copied();
    if let Some(event) = origin {
        if !matches(&send, event, 0)? { return None; }
    }
    let mut links = Vec::new();
    let mut endpoints = std::collections::BTreeSet::new();
    for row in items {
        if origin.is_none() { break; }
        let write = number(row["write"].as_str()?)?;
        let Some(event) = events.get(&write) else { continue };
        let object = number(row["object"].as_str()?)?;
        let relation = row["relation"].as_str()?;
        let args = [run.clone(), send.clone(), write.clone(), object.clone()];
        let key = serde_json::to_vec(&(&grant.workspace, &grant.release, relation, &args)).ok()?;
        if !matches!(relation, "R81" | "R82") || !matches(&write, event, 2)?
            || row["honey_id"] != format!("{:x}", Sha256::digest(key))
            || !eval.member("R40", &[write.clone(), object, Nat::from(1)]).ok()?
            || !eval.member(relation, &args).ok()? { return None; }
        endpoints.insert(send.clone());
        endpoints.insert(write);
        links.push(json!([row["honey_id"], event]));
    }
    if links.is_empty() && windows.is_empty() { return None; }
    let parents = coverage::groups(&p, &eval, &endpoints, &recording.parents)?;
    if active().ok()? != before { return None; }
    Some(json!({"run":grant.run,"deployment":recording.deployment,
        "generation":recording.generation,"send":origin.filter(|_| !links.is_empty()),
        "links":links,"windows":windows,"parents":parents}))
}
