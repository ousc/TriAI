//! S05 member operations share the authenticated, ordered lifecycle stream.
//! The receiver is the exact reference live at the operation, including its
//! acquisition sequence. A binding captures a value, not a spelling to look
//! up again at invocation. No observations here attest a universal target.
use super::{Error, EventKey, Nat, lifecycle::{Action, History, Reference}};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Value {
    /// The captured identity is qualified by the owning module's generation.
    Function(String),
    NonFunction,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interference {
    Proxy,
    Evaluation,
    Rewrite,
}

/// All IDs refer to archived values or conversion rules, never executable
/// expressions. Nulls and exceptions are separate paths, not missing IDs.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Route { Value, Null, Exception }

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conversion {
    pub input: String,
    pub rule: String,
    pub output: String,
    pub route: Route,
}

/// Binding, check and invocation IDs are sequence numbers in this stream.
/// Each Bind describes one invocation attempt, even for reused functions.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Member {
    Write { property: String, value: Value },
    /// None applies to the whole receiver. No finite alternative is needed
    /// to mark the result open when a loader can run arbitrary code.
    Intervene { property: Option<String>, kind: Interference, alternative: Option<String> },
    Bind { property: String },
    Check { binding: Nat, callable: bool },
    Pack { binding: Nat, index: usize, conversion: Conversion },
    Invoke { binding: Nat, check: Nat, site: String, arity: usize },
    Return { invocation: Nat, conversion: Conversion },
}

#[derive(Debug)]
pub struct Intervention<'a> {
    pub event: &'a EventKey,
    pub kind: Interference,
    pub alternative: Option<&'a str>,
}

#[derive(Debug)]
pub struct Call<'a> {
    pub receiver: &'a Reference,
    pub site: &'a str,
    pub property: &'a str,
    pub write: Option<&'a EventKey>,
    pub binding: &'a EventKey,
    pub checked: &'a EventKey,
    pub invoked: &'a EventKey,
    pub targets: BTreeSet<&'a str>,
    pub interference: Vec<Intervention<'a>>,
    /// Open is also true with a single named alternative and an unknown hook.
    pub open: bool,
    pub arguments: Vec<(&'a EventKey, &'a Conversion)>,
    /// No observation of a return says nothing about normal completion.
    pub result: Option<(&'a EventKey, &'a Conversion)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    StaleReceiver,
    MissingBinding,
    DifferentReceiver,
    NotCallable,
    MissingCheck,
    MissingArguments,
    MissingInvocation,
}

#[derive(Debug, Default)]
pub struct Trace<'a> {
    pub calls: Vec<Call<'a>>,
    pub gaps: Vec<(&'a EventKey, Gap)>,
}

struct Binding<'a> {
    receiver: &'a Reference,
    property: &'a str,
    event: &'a EventKey,
    write: Option<(&'a EventKey, &'a Value)>,
    check: Option<(&'a EventKey, bool)>,
    args: BTreeMap<usize, (&'a EventKey, &'a Conversion)>,
}

fn valid(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(char::is_control)
}

fn validate(conversion: &Conversion) -> Result<(), Error> {
    if valid(&conversion.input) && valid(&conversion.output) && valid(&conversion.rule) {
        Ok(())
    } else {
        Err(Error::Decode)
    }
}

impl Binding<'_> {
    fn validate_call(&self, check: &Nat, arity: usize) -> Result<(), Gap> {
        let (event, callable) = self.check.ok_or(Gap::MissingCheck)?;
        if &event.sequence != check { return Err(Gap::MissingCheck); }
        if !callable || matches!(self.write, Some((_, Value::NonFunction))) {
            return Err(Gap::NotCallable);
        }
        if self.args.len() != arity || self.args.keys().copied().ne(0..arity) {
            return Err(Gap::MissingArguments);
        }
        Ok(())
    }
}

/// Follow only measured receiver chains. The original header and raw bytes
/// for every event are available via History::sources. A stale operation is
/// never repaired by searching for a similarly named live property.
pub fn trace(history: &History) -> Result<Trace<'_>, Error> {
    let mut out = Trace::default();
    let mut writes = BTreeMap::new();
    let mut effects: BTreeMap<&Nat, Vec<(&EventKey, &Member)>> = BTreeMap::new();
    let mut bindings: BTreeMap<&Nat, Binding<'_>> = BTreeMap::new();
    let mut invoked: BTreeMap<&Nat, usize> = BTreeMap::new();
    let mut remaining = 1_000_000usize;
    for (key, reference) in history.uses() {
        let Action::Member { operation, .. } = &history.events()[key].action else { continue };
        let Some(receiver) = reference else {
            out.gaps.push((key, Gap::StaleReceiver));
            continue;
        };
        let owner = &receiver.acquired.sequence;
        match operation {
            Member::Write { property, value } => {
                if matches!(value, Value::Function(id) if !valid(id)) { return Err(Error::Decode); }
                writes.insert((owner, property.as_str()), (key, value));
            }
            Member::Intervene { alternative, .. } => {
                if alternative.as_deref().is_some_and(|id| !valid(id)) { return Err(Error::Decode); }
                effects.entry(owner).or_default().push((key, operation));
            }
            Member::Bind { property } => {
                let write = writes.get(&(owner, property.as_str())).copied();
                bindings.insert(&key.sequence, Binding {
                    receiver, property, event: key, write, check: None, args: BTreeMap::new(),
                });
            }
            Member::Check { binding, .. } | Member::Pack { binding, .. }
            | Member::Invoke { binding, .. } => {
                let Some(bound) = bindings.get_mut(binding) else {
                    out.gaps.push((key, Gap::MissingBinding));
                    continue;
                };
                if bound.receiver != receiver {
                    out.gaps.push((key, Gap::DifferentReceiver));
                    continue;
                }
                match operation {
                    Member::Check { callable, .. } => {
                        bound.check = Some((key, *callable));
                    }
                    Member::Pack { index, conversion, .. } => {
                        validate(conversion)?;
                        if bound.args.insert(*index, (key, conversion)).is_some() {
                            return Err(Error::Ambiguous);
                        }
                    }
                    Member::Invoke { check, site, arity, .. } => {
                        if !valid(site) { return Err(Error::Decode); }
                        let bound = bindings.remove(binding).ok_or(Error::Lifecycle)?;
                        if let Err(reason) = bound.validate_call(check, *arity) {
                            out.gaps.push((key, reason));
                            continue;
                        }
                        let mut targets = BTreeSet::new();
                        let known = if let Some((_, Value::Function(id))) = bound.write {
                            targets.insert(id.as_str());
                            true
                        } else {
                            false
                        };
                        let mut interference = Vec::new();
                        for &(event, op) in effects.get(owner).into_iter().flatten() {
                            remaining = remaining.checked_sub(1).ok_or(Error::Limit)?;
                            let Member::Intervene { property, kind, alternative } = op else {
                                return Err(Error::Decode);
                            };
                            if property.as_deref().is_some_and(|p| p != bound.property) { continue; }
                            if let Some(id) = alternative { targets.insert(id.as_str()); }
                            interference.push(Intervention {
                                event, kind: *kind, alternative: alternative.as_deref(),
                            });
                        }
                        invoked.insert(&key.sequence, out.calls.len());
                        out.calls.push(Call {
                            receiver, site, property: bound.property,
                            write: bound.write.map(|(event, _)| event), binding: bound.event,
                            checked: bound.check.ok_or(Error::Lifecycle)?.0, invoked: key,
                            targets, open: !known || !interference.is_empty(), interference,
                            arguments: bound.args.into_values().collect(), result: None,
                        });
                    }
                    _ => return Err(Error::Decode),
                }
            }
            Member::Return { invocation, conversion } => {
                validate(conversion)?;
                let Some(&index) = invoked.get(invocation) else {
                    out.gaps.push((key, Gap::MissingInvocation));
                    continue;
                };
                let call = &mut out.calls[index];
                if call.receiver != receiver {
                    out.gaps.push((key, Gap::DifferentReceiver));
                } else if call.result.replace((key, conversion)).is_some() {
                    return Err(Error::Ambiguous);
                }
            }
        }
    }
    Ok(out)
}
