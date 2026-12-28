//! Conditional listener-state transitions for the local ArkTS subset. The
//! method models below are hypotheses until the API contract is verified.
use super::{Event, Gap, Link, Node, Path, Registration, Scan, Span, Value, children, unwrapped};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub enum Read {
    Snapshot,
    InitialLength,
    Live,
    Some,
    Every,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum Action {
    Share,
    Copy { from: Span },
    Append(Registration),
    Duplicate { identity: Span },
    Replace { index: usize, with: Registration },
    Remove { index: Option<usize> },
    Clear,
    Destroy,
    Begin(Read),
    Lock,
    Unlock,
    Consume { ticket: usize },
    Fetch { index: usize, identity: Span },
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Transition {
    pub previous: Option<usize>,
    pub frame: Option<usize>,
    pub allocation: Span,
    /// None denotes a whole-container operation.
    pub event: Option<Event>,
    pub site: Span,
    pub conditions: BTreeMap<usize, bool>,
    pub action: Action,
}

impl Scan<'_> {
    pub(super) fn record(&mut self, path: &mut Path, allocation: Span, event: Option<Event>,
        site: Span, action: Action)
    {
        let previous = path.last.replace(self.out.transitions.len());
        self.out.transitions.push(Transition {
            previous, frame: self.frames.last().copied(),
            allocation, event, site, conditions: path.guards.clone(), action,
        });
    }

    pub(super) fn register(&mut self, path: &mut Path, allocation: Span, event: Event,
        write: Registration, unique: bool)
    {
        let list = path.writes.entry((allocation.start, event.clone())).or_default();
        let action = if unique && list.iter().any(|w| w.callback.identity == write.callback.identity) {
            Action::Duplicate { identity: write.callback.identity.clone() }
        } else {
            list.push(write.clone());
            Action::Append(write.clone())
        };
        self.record(path, allocation, Some(event), write.site, action);
    }

    pub(super) fn initializer(&mut self, path: &mut Path, node: Node<'_>) -> Value {
        let node = unwrapped(node);
        // Spread and a zero-argument slice copy the slots, not the callbacks.
        let source = match node.kind() {
            "array" if children(node).count() == 1 => children(node).next()
                .filter(|n| n.kind() == "spread_element").and_then(|n| children(n).next()),
            "call_expression" => node.child_by_field_name("function").and_then(|f| {
                let method = f.child_by_field_name("property")?;
                let args = node.child_by_field_name("arguments")?;
                if self.raw(method) == "slice" && children(args).next().is_none() {
                    f.child_by_field_name("object")
                } else { None }
            }),
            _ => None,
        };
        if let Some(source) = source {
            let Value::Object(from) = self.value(path, source) else {
                self.gap(source, Gap::Identity);
                return Value::Unknown;
            };
            if path.escaped.contains(&from.start) || path.destroyed.contains(&from.start) {
                self.gap(source, Gap::Escape);
                return Value::Unknown;
            }
            let original = path.writes.get(&(from.start, Event::List));
            let count = original.map_or(0, Vec::len);
            if count > self.remaining {
                self.gap(node, Gap::Limit);
                return Value::Unknown;
            }
            self.remaining -= count;
            let list = original.cloned().unwrap_or_default();
            let copy = node.byte_range();
            path.writes.insert((copy.start, Event::List), list);
            self.record(path, copy.clone(), Some(Event::List), copy.clone(), Action::Copy { from });
            return Value::Object(copy);
        }
        if node.kind() == "array" {
            // Preserve repeated references. A sparse literal must not be
            // compacted into a dense list by iterating only named children.
            let mut expect_item = true;
            let mut writes = vec![];
            for part in (0..node.child_count()).filter_map(|i| node.child(i)) {
                if part.is_extra() || matches!(part.kind(), "[" | "]") { continue; }
                if part.kind() == "," && !expect_item {
                    expect_item = true;
                    continue;
                }
                if !expect_item || part.kind() == "," || self.remaining == 0 {
                    self.gap(node, Gap::Mutation);
                    return Value::Unknown;
                }
                self.remaining -= 1;
                let Value::Callback(callback) = self.value(path, part) else {
                    self.gap(part, Gap::Callback);
                    return Value::Unknown;
                };
                writes.push(Registration {
                    site: node.byte_range(), argument: part.byte_range(), callback, once: false,
                    ticket: self.out.transitions.len() + writes.len(),
                });
                expect_item = false;
            }
            for write in writes { self.register(path, node.byte_range(), Event::List, write, false); }
            return Value::Object(node.byte_range());
        }
        let value = self.value(path, node);
        if node.kind() == "identifier" && let Value::Object(span) = &value {
            self.record(path, span.clone(), None, node.byte_range(), Action::Share);
        }
        value
    }

    /// Reject sparse extensions: a hole behaves differently under forEach
    /// and the array iterator, and cannot be represented as a callback.
    pub(super) fn assign_list(&mut self, path: &mut Path, expr: Node<'_>,
        left: Node<'_>, right: Node<'_>) -> bool
    {
        let Some(receiver) = left.child_by_field_name("object") else { return false };
        let Value::Object(allocation) = self.value(path, receiver) else { return false };
        if path.destroyed.contains(&allocation.start) || path.escaped.contains(&allocation.start) {
            self.gap(receiver, Gap::Mutation);
            return true;
        }
        let key = (allocation.start, Event::List);
        let action = if left.child_by_field_name("property").is_some_and(|p| self.raw(p) == "length")
            && self.raw(right) == "0"
        {
            path.writes.remove(&key);
            Action::Clear
        } else if let Some(index) = left.child_by_field_name("index")
            .and_then(|n| self.raw(n).parse::<usize>().ok())
            && let Value::Callback(callback) = self.value(path, right)
        {
            let list = path.writes.entry(key).or_default();
            let with = Registration { site: expr.byte_range(), argument: right.byte_range(),
                callback, once: false, ticket: self.out.transitions.len() };
            if index < list.len() {
                list[index] = with.clone();
                Action::Replace { index, with }
            } else if index == list.len() {
                list.push(with.clone());
                Action::Append(with)
            } else {
                self.escape(path, receiver);
                return true;
            }
        } else {
            self.escape(path, receiver);
            return false;
        };
        self.record(path, allocation, Some(Event::List), expr.byte_range(), action);
        true
    }

    pub(super) fn mutate(&mut self, path: &mut Path, node: Node<'_>, receiver: Node<'_>,
        name: &str, args: &[Node<'_>]) -> bool
    {
        if !matches!(name, "removeListener" | "removeEventListener" | "off"
            | "removeAllListeners" | "clear" | "destroy" | "shift" | "pop" | "splice") {
            return false;
        }
        let Value::Object(allocation) = self.value(path, receiver) else {
            self.gap(receiver, Gap::Identity);
            return true;
        };
        let id = allocation.start;
        if path.escaped.contains(&id) || path.destroyed.contains(&id) {
            self.gap(receiver, Gap::Mutation);
            return true;
        }
        let (event, action) = match (name, args) {
            ("removeAllListeners" | "clear" | "destroy", []) => {
                path.writes.retain(|(owner, _), _| *owner != id);
                if name == "destroy" {
                    path.destroyed.insert(id);
                    (None, Action::Destroy)
                } else { (None, Action::Clear) }
            }
            ("removeAllListeners", [key]) => {
                let Value::Key(text) = self.value(path, *key) else {
                    self.escape(path, receiver);
                    return true;
                };
                let event = Event::Literal(text);
                path.writes.remove(&(id, event.clone()));
                (Some(event), Action::Clear)
            }
            ("shift" | "pop", []) => {
                let list = path.writes.entry((id, Event::List)).or_default();
                let index = list.len().checked_sub(1).map(|last| if name == "pop" { last } else { 0 });
                if let Some(i) = index { list.remove(i); }
                (Some(Event::List), Action::Remove { index })
            }
            ("splice", [offset, count]) if self.raw(*count) == "1" => {
                let Ok(position) = self.raw(*offset).parse::<usize>() else {
                    self.escape(path, receiver);
                    return true;
                };
                let list = path.writes.entry((id, Event::List)).or_default();
                let index = (position < list.len()).then_some(position);
                if let Some(i) = index { list.remove(i); }
                (Some(Event::List), Action::Remove { index })
            }
            ("removeListener" | "removeEventListener" | "off", [key, listener]) => {
                let (Value::Key(text), Value::Callback(target)) =
                    (self.value(path, *key), self.value(path, *listener)) else {
                    self.escape(path, receiver);
                    return true;
                };
                let event = Event::Literal(text);
                let list = path.writes.entry((id, event.clone())).or_default();
                let index = list.iter().rposition(|w| w.callback.identity == target.identity);
                if let Some(i) = index { list.remove(i); }
                (Some(event), Action::Remove { index })
            }
            _ => {
                self.escape(path, receiver);
                return true;
            }
        };
        self.record(path, allocation, event, node.byte_range(), action);
        true
    }

    pub(super) fn live_loop(&mut self, path: &mut Path, node: Node<'_>) {
        let Some(left) = node.child_by_field_name("left") else { return self.gap(node, Gap::Control) };
        let Some(right) = node.child_by_field_name("right") else { return self.gap(node, Gap::Control) };
        let Some(body) = node.child_by_field_name("body") else { return self.gap(node, Gap::Control) };
        if left.kind() != "identifier" || self.text[left.end_byte()..right.start_byte()].trim() != "of" {
            return self.gap(node, Gap::Control);
        }
        let Value::Object(allocation) = self.initializer(path, right) else {
            return self.gap(right, Gap::Identity);
        };
        self.iterate(path, allocation, node, left, body, Read::Live);
    }

    /// Model a direct element invocation followed by zero or more explicit
    /// list mutations. Re-read the slot on every step, even with a fixed
    /// bound. Unbounded self-appends stop at a recorded unresolved prefix.
    pub(super) fn iterate(&mut self, path: &mut Path, allocation: Span, node: Node<'_>,
        formal: Node<'_>, body: Node<'_>, mode: Read)
    {
        let key = (allocation.start, Event::List);
        if path.escaped.contains(&allocation.start) || path.destroyed.contains(&allocation.start) {
            return self.gap(node, Gap::Mutation);
        }
        let mut calls = vec![];
        if body.kind() == "statement_block" {
            if matches!(mode, Read::Some | Read::Every) {
                return self.gap(body, Gap::Control);
            }
            for statement in children(body) {
                if statement.kind() != "expression_statement" {
                    return self.gap(statement, Gap::Control);
                }
                let Some(expr) = children(statement).next() else { return self.gap(statement, Gap::Syntax) };
                calls.push(expr);
            }
        } else if body.kind() == "expression_statement" {
            calls.extend(children(body));
        } else { calls.push(body); }
        let Some((invoke, changes)) = calls.split_first() else { return self.gap(node, Gap::Callback) };
        if invoke.kind() != "call_expression" || !invoke.child_by_field_name("function")
            .is_some_and(|f| f.kind() == "identifier" && self.raw(f) == self.raw(formal))
        {
            return self.gap(*invoke, Gap::Callback);
        }
        for change in changes {
            if change.kind() != "call_expression" || !change.child_by_field_name("function")
                .and_then(|f| f.child_by_field_name("property"))
                .is_some_and(|p| matches!(self.raw(p), "push" | "pop" | "shift" | "clear" | "splice"))
            {
                return self.gap(*change, Gap::Mutation);
            }
        }
        let Some(frame) = self.begin(path, node, allocation.clone(), Event::List, mode) else { return };
        let bound = path.writes.get(&key).map_or(0, Vec::len);
        let mut index = 0;
        while mode == Read::Live || index < bound {
            let Some(write) = path.writes.get(&key).and_then(|v| v.get(index)).cloned() else { break };
            if index >= 1024 || self.remaining <= changes.len() {
                path.escaped.insert(allocation.start);
                self.gap(node, Gap::Limit);
                path.uncertain = true;
                break;
            }
            self.remaining -= 1 + changes.len();
            self.record(path, allocation.clone(), Some(Event::List), invoke.byte_range(),
                Action::Fetch { index, identity: write.callback.identity.clone() });
            let listener = write.callback.clone();
            self.out.links.push(Link {
                allocation: allocation.clone(), event: Event::List, write,
                dispatch: node.byte_range(), indirect_call: Some(invoke.byte_range()),
                conditions: path.guards.clone(),
            });
            let result = self.step(path, frame, node);
            if path.raised.is_some() { break; }
            if matches!(mode, Read::Some | Read::Every) {
                match result {
                    super::Outcome::Returned(value) if value == (mode == Read::Some) => {
                        self.out.sequences[frame].exit = super::Exit::ShortCircuit(value);
                        break;
                    }
                    super::Outcome::Returned(_) => {}
                    _ => { path.uncertain = true; break; }
                }
            }
            path.scopes.push(BTreeMap::from([(self.raw(formal).to_owned(), super::Binding {
                origin: formal.byte_range(), truth: formal.start_byte(),
                value: Value::Callback(listener),
            })]));
            for change in changes { self.call(path, *change); }
            path.scopes.pop();
            index += 1;
        }
        self.end(path, frame);
    }
}
