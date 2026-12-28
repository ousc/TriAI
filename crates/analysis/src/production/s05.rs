//! S05: offline intake of flattened Chrome DevTools Protocol traffic.
//! The host supplies a contiguous, bidirectional capture as runtime excerpts.
//! A CDP target is a debugging boundary only. Actual runtime, context and
//! reference lifetimes require the separate authenticated lifecycle stream.
//! A parsed module is not proof of evaluation. Only an explicit module scope
//! in a paused frame witnesses an object, and only for that pause.
use crate::runtime::{EventIndex, EventKey, Kind, Report};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

pub mod lifecycle;
pub mod names;
pub mod dispatch;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Stream,
    Decode,
    Lifecycle,
    Ambiguous,
    Limit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub build: Nat,
    pub deployment: Nat,
    pub target: String,
    pub created: EventKey,
    pub session: String,
    pub attached: EventKey,
    pub context: i64,
    pub entered: EventKey,
    pub script: String,
    pub url: String,
    /// Opaque scriptParsed.hash supplied by the runtime.
    pub revision: String,
    pub generation: EventKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub module: Module,
    pub pause: EventKey,
    pub handle: String,
}

#[derive(Debug)]
pub enum Operation {
    TargetCreated(String),
    TargetDestroyed(String),
    TargetCrashed(String),
    Attached(String),
    Detached(String),
    ContextCreated(i64),
    ContextDestroyed(i64),
    Cleared,
    Parsed(usize),
    /// Indices into the object history, in frame and scope order.
    Paused(Vec<usize>),
    Resumed,
    ReleaseRequested(String),
    ReleaseGroupRequested(String),
    /// The capture does not identify this frame's module revision.
    Unresolved(String),
}

#[derive(Default)]
pub struct Collection {
    index: EventIndex,
    events: Vec<(EventKey, Operation)>,
    modules: Vec<Module>,
    objects: Vec<Object>,
    sessions: BTreeMap<String, Session>,
    targets: BTreeMap<String, EventKey>,
}

#[derive(Default)]
struct Session {
    target: String,
    contexts: BTreeMap<i64, EventKey>,
    // None denotes a script with no attested module revision.
    scripts: BTreeMap<String, Option<usize>>,
    paused: bool,
    handles: BTreeMap<String, usize>,
}

#[derive(Deserialize)]
struct Message<'a> {
    method: Option<String>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    id: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target { target_id: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attach { target_info: Target, session_id: Option<String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detach { session_id: String }
#[derive(Deserialize)]
struct Context { id: i64 }
#[derive(Deserialize)]
struct Enter { context: Context }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Exit { execution_context_id: i64 }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Script {
    script_id: String,
    execution_context_id: i64,
    url: String,
    hash: String,
    is_module: Option<bool>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pause { call_frames: Vec<Frame> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Frame { location: Location, scope_chain: Vec<Scope> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location { script_id: String }
#[derive(Deserialize)]
struct Scope {
    #[serde(rename = "type")]
    kind: String,
    object: Remote,
    #[serde(rename = "startLocation")]
    start: Option<Location>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remote { object_id: Option<String> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Group { object_group: String }

fn params<T: DeserializeOwned>(msg: &Message<'_>) -> Result<T, Error> {
    serde_json::from_str(msg.params.ok_or(Error::Decode)?.get()).map_err(|_| Error::Decode)
}

fn name(value: String) -> Result<String, Error> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        Err(Error::Decode)
    } else {
        Ok(value)
    }
}

impl Collection {
    pub fn events(&self) -> &[(EventKey, Operation)] { &self.events }
    pub fn modules(&self) -> &[Module] { &self.modules }
    pub fn objects(&self) -> &[Object] { &self.objects }
    pub fn sources(&self, key: &EventKey) -> &[Report] { self.index.sources(key) }

    /// Never resolve an old handle by its raw string alone. Different
    /// instances, context incarnations, parses and pauses may reuse it.
    pub fn current(&self, object: &Object) -> bool {
        self.sessions.get(&object.module.session)
            .and_then(|s| s.handles.get(&object.handle))
            .and_then(|&index| self.objects.get(index)) == Some(object)
    }

    fn event(&mut self, key: EventKey, msg: Message<'_>, attachments: &mut BTreeMap<String, EventKey>)
        -> Result<(), Error>
    {
        let Some(method) = msg.method.as_deref() else {
            // A command response never establishes a new object binding.
            return msg.id.map(|_| ()).ok_or(Error::Decode);
        };
        let op = match method {
            "Target.targetCreated" => {
                let id = name(params::<Attach>(&msg)?.target_info.target_id)?;
                if self.targets.insert(id.clone(), key.clone()).is_some() {
                    return Err(Error::Lifecycle);
                }
                Operation::TargetCreated(id)
            }
            "Target.targetCrashed" => {
                let id = params::<Target>(&msg)?.target_id;
                if !self.targets.contains_key(&id) { return Err(Error::Lifecycle); }
                self.sessions.retain(|_, s| s.target != id);
                Operation::TargetCrashed(id)
            }
            "Target.targetDestroyed" => {
                let id = params::<Target>(&msg)?.target_id;
                self.targets.remove(&id).ok_or(Error::Lifecycle)?;
                self.sessions.retain(|_, s| s.target != id);
                Operation::TargetDestroyed(id)
            }
            "Target.attachedToTarget" => {
                let a: Attach = params(&msg)?;
                let id = name(a.session_id.ok_or(Error::Decode)?)?;
                let target = a.target_info.target_id;
                if !self.targets.contains_key(&target)
                    || attachments.insert(id.clone(), key.clone()).is_some()
                {
                    return Err(Error::Lifecycle);
                }
                self.sessions.insert(id.clone(), Session { target, ..Session::default() });
                Operation::Attached(id)
            }
            "Target.detachedFromTarget" => {
                let id = params::<Detach>(&msg)?.session_id;
                if !attachments.contains_key(&id) { return Err(Error::Lifecycle); }
                self.sessions.remove(&id);
                Operation::Detached(id)
            }
            "Runtime.executionContextCreated" | "Runtime.executionContextDestroyed"
            | "Runtime.executionContextsCleared" | "Debugger.scriptParsed"
            | "Debugger.paused" | "Debugger.resumed" | "Runtime.releaseObject"
            | "Runtime.releaseObjectGroup" => {
                let id = msg.session.as_ref().ok_or(Error::Stream)?;
                let s = self.sessions.get_mut(id).ok_or(Error::Lifecycle)?;
                match method {
                    "Runtime.executionContextCreated" => {
                        let context = params::<Enter>(&msg)?.context.id;
                        if s.contexts.insert(context, key.clone()).is_some() {
                            return Err(Error::Lifecycle);
                        }
                        Operation::ContextCreated(context)
                    }
                    "Runtime.executionContextDestroyed" => {
                        let context = params::<Exit>(&msg)?.execution_context_id;
                        s.contexts.remove(&context).ok_or(Error::Lifecycle)?;
                        s.scripts.retain(|_, index| index.is_none_or(|i| self.modules[i].context != context));
                        s.handles.retain(|_, &mut i| self.objects[i].module.context != context);
                        Operation::ContextDestroyed(context)
                    }
                    "Runtime.executionContextsCleared" => {
                        s.contexts.clear();
                        s.scripts.clear();
                        s.handles.clear();
                        s.paused = false;
                        Operation::Cleared
                    }
                    "Debugger.scriptParsed" => {
                        let script: Script = params(&msg)?;
                        let context = script.execution_context_id;
                        let token = name(script.script_id)?;
                        // A replacement script ID invalidates all old scope
                        // witnesses even if the hash and URL stayed equal.
                        if let Some(Some(old)) = s.scripts.insert(token.clone(), None) {
                            s.handles.retain(|_, &mut i| self.objects[i].module != self.modules[old]);
                        }
                        if script.is_module != Some(true) || script.hash.trim().is_empty() {
                            return Ok(());
                        }
                        // Another parse under the same URL may represent a
                        // reload. Retire matching live handles conservatively;
                        // never use URL equality to merge the module records.
                        if !script.url.is_empty() {
                            s.handles.retain(|_, i| {
                                let old = &self.objects[*i].module;
                                old.context != context || old.url != script.url
                            });
                        }
                        let index = self.modules.len();
                        let h = self.index.sources(&key).first().ok_or(Error::Stream)?.header();
                        self.modules.push(Module {
                            build: h.build.clone(),
                            deployment: h.deployment.clone(),
                            target: s.target.clone(),
                            created: self.targets[&s.target].clone(),
                            session: id.clone(),
                            attached: attachments[id].clone(),
                            context,
                            entered: s.contexts.get(&context).ok_or(Error::Lifecycle)?.clone(),
                            script: token.clone(),
                            url: script.url,
                            revision: name(script.hash)?,
                            generation: key.clone(),
                        });
                        s.scripts.insert(token, Some(index));
                        Operation::Parsed(index)
                    }
                    "Debugger.paused" => {
                        if s.paused { return Err(Error::Lifecycle); }
                        s.paused = true;
                        let mut seen = vec![];
                        for frame in params::<Pause>(&msg)?.call_frames {
                            for scope in frame.scope_chain.into_iter().filter(|s| s.kind == "module") {
                                let script = &frame.location.script_id;
                                let binding = s.scripts.get(script).copied().flatten();
                                let Some((index, handle)) = binding.zip(scope.object.object_id) else {
                                    self.events.push((key.clone(), Operation::Unresolved(script.clone())));
                                    continue;
                                };
                                if scope.start.is_some_and(|location| location.script_id != *script) {
                                    return Err(Error::Ambiguous);
                                }
                                let handle = name(handle)?;
                                if let Some(&prior) = s.handles.get(&handle) {
                                    if self.objects[prior].module != self.modules[index] {
                                        return Err(Error::Ambiguous);
                                    }
                                    seen.push(prior);
                                } else {
                                    let position = self.objects.len();
                                    s.handles.insert(handle.clone(), position);
                                    self.objects.push(Object {
                                        module: self.modules[index].clone(), pause: key.clone(), handle,
                                    });
                                    seen.push(position);
                                }
                            }
                        }
                        Operation::Paused(seen)
                    }
                    "Debugger.resumed" => {
                        s.handles.clear();
                        s.paused = false;
                        Operation::Resumed
                    }
                    "Runtime.releaseObject" => {
                        let handle = name(params::<Remote>(&msg)?.object_id.ok_or(Error::Decode)?)?;
                        s.handles.remove(&handle);
                        Operation::ReleaseRequested(handle)
                    }
                    _ => {
                        // Group membership isn't carried by paused frames.
                        // Retire witnesses on request, without asserting a
                        // successful release or guessing group membership.
                        s.handles.clear();
                        Operation::ReleaseGroupRequested(params::<Group>(&msg)?.object_group)
                    }
                }
            }
            _ => return Ok(()),
        };
        self.events.push((key, op));
        Ok(())
    }
}

/// Authorization covers header, direction, original bytes and capture order.
/// Out-of-order delivery is sorted by the recorder's sequence, not time.
/// Missing events could conceal a release, so a gap rejects the stream.
fn stream(reports: &[Report], mut authorize: impl FnMut(&Report) -> bool)
    -> Result<(EventIndex, BTreeSet<EventKey>), Error>
{
    let first = reports.first().ok_or(Error::Stream)?.header();
    let Kind::Event(start) = &first.kind else { return Err(Error::Stream) };
    let mut index = EventIndex::default();
    let mut keys = BTreeSet::new();
    for report in reports {
        if !authorize(report) { return Err(Error::Unauthorized); }
        let h = report.header();
        let Kind::Event(key) = &h.kind else { return Err(Error::Stream) };
        if h.build != first.build || h.deployment != first.deployment
            || key.run != start.run || key.instance != start.instance || key.attempt != start.attempt
        {
            return Err(Error::Stream);
        }
        index.insert(report.clone()).map_err(|_| Error::Stream)?;
        keys.insert(key.clone());
    }
    for (previous, key) in keys.iter().zip(keys.iter().skip(1)) {
        if &previous.sequence.0 + 1u32 != key.sequence.0 {
            return Err(Error::Stream);
        }
    }
    Ok((index, keys))
}

/// Collect debugging observations only. The host authenticates original
/// bidirectional CDP frames, including their capture order and direction.
pub fn collect(reports: &[Report], authorize: impl FnMut(&Report) -> bool)
    -> Result<Collection, Error>
{
    let (index, keys) = stream(reports, authorize)?;
    let mut result = Collection { index, ..Collection::default() };
    let mut attachments = BTreeMap::new();
    for key in keys {
        let report = result.index.sources(&key).first().ok_or(Error::Stream)?.clone();
        let msg = serde_json::from_slice(report.excerpt()).map_err(|_| Error::Decode)?;
        result.event(key, msg, &mut attachments)?;
    }
    Ok(result)
}
