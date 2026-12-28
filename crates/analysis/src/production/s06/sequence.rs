//! Source-level synchronous schedules. A lock call is a lexical boundary,
//! not evidence that another thread used the same lock. Once an object has
//! escaped, even the first slot cannot be asserted from this source alone.
use super::{Action, Event, Gap, Link, Node, Path, Read, Scan, Span, Value, children,
    parameters, unwrapped};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum Outcome {
    Returned(bool),
    Fallthrough,
    Threw(Span),
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub enum Exit {
    Exhausted,
    ShortCircuit(bool),
    Threw(Span),
    Open,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CallStep {
    /// Index into Collection.links. Repeated registrations keep separate
    /// entries; nested dispatches receive their own frames.
    pub link: usize,
    pub outcome: Outcome,
    pub held: BTreeMap<usize, Span>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Sequence {
    pub begin: Option<usize>,
    pub last: Option<usize>,
    pub parent: Option<usize>,
    pub site: Span,
    pub allocation: Span,
    pub event: Option<Event>,
    pub mode: Option<Read>,
    pub conditions: BTreeMap<usize, bool>,
    pub calls: Vec<CallStep>,
    pub exit: Exit,
    /// Remaining registration tickets in storage order, including repeats.
    /// None denotes an open boundary and must not be read as an empty list.
    pub remaining: Option<Vec<usize>>,
}

impl Scan<'_> {
    pub(super) fn lock(&mut self, path: &mut Path, node: Node<'_>, receiver: Node<'_>, take: bool) {
        let Value::Object(lock) = self.value(path, receiver) else {
            path.uncertain = true;
            return self.gap(node, Gap::Order);
        };
        if path.escaped.contains(&lock.start) || path.destroyed.contains(&lock.start)
            || take == path.locks.contains_key(&lock.start)
        {
            path.uncertain = true;
            return self.gap(node, Gap::Order);
        }
        if take {
            path.locks.insert(lock.start, node.byte_range());
        } else {
            path.locks.remove(&lock.start);
        }
        self.record(path, lock, None, node.byte_range(), if take { Action::Lock } else { Action::Unlock });
    }

    pub(super) fn open_order(&mut self, path: &Path, site: Node<'_>, allocation: Span) {
        self.out.sequences.push(Sequence {
            begin: None, last: path.last,
            parent: self.frames.last().copied(), site: site.byte_range(), allocation,
            event: None, mode: None, conditions: path.guards.clone(),
            calls: vec![], exit: Exit::Open, remaining: None,
        });
        self.gap(site, Gap::Order);
    }

    pub(super) fn begin(&mut self, path: &mut Path, site: Node<'_>, allocation: Span,
        event: Event, mode: Read) -> Option<usize>
    {
        if self.frames.len() >= 24 || self.remaining == 0 {
            path.uncertain = true;
            self.open_order(path, site, allocation);
            self.gap(site, Gap::Limit);
            return None;
        }
        self.record(path, allocation.clone(), Some(event.clone()), site.byte_range(), Action::Begin(mode));
        let frame = self.out.sequences.len();
        self.out.sequences.push(Sequence {
            begin: path.last, last: None,
            parent: self.frames.last().copied(), site: site.byte_range(), allocation,
            event: Some(event), mode: Some(mode), conditions: path.guards.clone(),
            calls: vec![], exit: Exit::Exhausted, remaining: None,
        });
        self.frames.push(frame);
        Some(frame)
    }

    pub(super) fn end(&mut self, path: &Path, frame: usize) {
        self.frames.pop();
        let sequence = &mut self.out.sequences[frame];
        sequence.last = path.last;
        let container = sequence.allocation.start;
        if path.uncertain || path.escaped.contains(&container) {
            sequence.exit = Exit::Open;
            return;
        }
        if let Some(site) = &path.raised {
            sequence.exit = Exit::Threw(site.clone());
        }
        if let Some(event) = &sequence.event {
            sequence.remaining = Some(path.writes.get(&(container, event.clone()))
                .into_iter().flatten().map(|w| w.ticket).collect());
        }
    }

    pub(super) fn snapshot(&mut self, path: &mut Path, allocation: Span, event: Event, node: Node<'_>) {
        let key = (allocation.start, event.clone());
        let Some(frame) = self.begin(path, node, allocation.clone(), event.clone(), Read::Snapshot)
            else { return };
        // Snapshot ticket order before any listener executes. A nested emit
        // sees the current store; the outer activation keeps its own snapshot.
        let source = path.writes.get(&key);
        if source.map_or(0, Vec::len) > self.remaining {
            path.uncertain = true;
            self.gap(node, Gap::Limit);
            return self.end(path, frame);
        }
        let snapshot = source.cloned().unwrap_or_default();
        self.remaining -= snapshot.len();
        for (index, write) in snapshot.into_iter().enumerate() {
            if write.once {
                if !path.consumed.insert(write.ticket) { continue; }
                if let Some(list) = path.writes.get_mut(&key) {
                    list.retain(|w| w.ticket != write.ticket);
                }
                self.record(path, allocation.clone(), Some(event.clone()), node.byte_range(),
                    Action::Consume { ticket: write.ticket });
            }
            self.record(path, allocation.clone(), Some(event.clone()), node.byte_range(),
                Action::Fetch { index, identity: write.callback.identity.clone() });
            self.out.links.push(Link {
                allocation: allocation.clone(), event: event.clone(), write,
                dispatch: node.byte_range(), indirect_call: None, conditions: path.guards.clone(),
            });
            self.step(path, frame, node);
            if path.raised.is_some() { break; }
        }
        self.end(path, frame);
    }

    pub(super) fn step(&mut self, path: &mut Path, frame: usize, node: Node<'_>) -> Outcome {
        // After an unknown exit the outer links are still candidate sites,
        // but no further entry belongs to the known prefix.
        if path.uncertain { return Outcome::Unknown; }
        let link = self.out.links.len() - 1;
        let held = path.locks.clone();
        let callback = &self.out.links[link].write.callback;
        let site = callback.identity.clone();
        let body = self.root.named_descendant_for_byte_range(site.start, site.end)
            .filter(|n| n.byte_range() == site && !callback.parameter);
        let outcome = body.map_or(Outcome::Unknown, |n| self.evaluate(path, n));
        match &outcome {
            Outcome::Threw(site) => path.raised = Some(site.clone()),
            Outcome::Unknown => {
                path.uncertain = true;
                self.gap(node, Gap::Order);
            }
            _ => {}
        }
        self.out.sequences[frame].calls.push(CallStep { link, held, outcome: outcome.clone() });
        outcome
    }

    fn evaluate(&mut self, path: &mut Path, function: Node<'_>) -> Outcome {
        // Never substitute a same-spelled local for a parameter or run an
        // asynchronous body as an ordinary synchronous callback.
        if !parameters(function).is_empty() || self.raw(function).starts_with("async ") {
            return Outcome::Unknown;
        }
        let Some(body) = function.child_by_field_name("body") else { return Outcome::Unknown };
        if body.kind() != "statement_block" {
            return self.expression(path, unwrapped(body));
        }
        for stmt in children(body) {
            if self.remaining == 0 { return Outcome::Unknown; }
            self.remaining -= 1;
            match stmt.kind() {
                "return_statement" => return children(stmt).next().map_or(Outcome::Fallthrough,
                    |v| self.expression(path, unwrapped(v))),
                "throw_statement" => return Outcome::Threw(stmt.byte_range()),
                "expression_statement" => {
                    let Some(expr) = children(stmt).next() else { return Outcome::Unknown };
                    match self.expression(path, unwrapped(expr)) {
                        Outcome::Fallthrough | Outcome::Returned(_) => {}
                        other => return other,
                    }
                }
                "empty_statement" => {}
                _ => return Outcome::Unknown,
            }
        }
        Outcome::Fallthrough
    }

    fn expression(&mut self, path: &mut Path, expr: Node<'_>) -> Outcome {
        match expr.kind() {
            "true" => Outcome::Returned(true),
            "false" => Outcome::Returned(false),
            "call_expression" => {
                // A same-named variable in the caller's block cannot supply
                // the captured receiver. Require the binding's lexical scope
                // to contain this expression before interpreting reentry.
                let Some(receiver) = expr.child_by_field_name("function")
                    .and_then(|f| f.child_by_field_name("object"))
                    .filter(|n| n.kind() == "identifier")
                else { return Outcome::Unknown };
                let Some(binding) = path.get(self.raw(receiver)) else { return Outcome::Unknown };
                let declaration = self.root.named_descendant_for_byte_range(
                    binding.origin.start, binding.origin.end,
                );
                let scope = std::iter::successors(declaration, |n| n.parent())
                    .find(|n| matches!(n.kind(), "program" | "statement_block"));
                if !scope.is_some_and(|n| n.start_byte() <= expr.start_byte()
                    && expr.end_byte() <= n.end_byte())
                {
                    return Outcome::Unknown;
                }
                let gaps = self.out.unresolved.len();
                self.call(path, expr);
                if let Some(site) = &path.raised {
                    Outcome::Threw(site.clone())
                } else if path.uncertain || self.out.unresolved.len() != gaps {
                    Outcome::Unknown
                } else { Outcome::Fallthrough }
            }
            _ => Outcome::Unknown,
        }
    }
}
