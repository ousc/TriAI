//! S06 local ArkTS registration/dispatch slices. A link is a candidate
//! storage path, never evidence that the member implements an event API or
//! that a callback ran. State transitions retain their path guards and
//! original byte ranges in the same Parsed file.
use crate::{nodes::{Span, children}, syntax::{Error, Parsed, Version}};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;
mod listeners;
mod sequence;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;
pub use listeners::{Action, Read, Transition};
pub use sequence::{CallStep, Exit, Outcome, Sequence};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Callback {
    /// Object compared by deduplication/removal. Distinct wrappers can
    /// forward to the same origin without being the same listener.
    pub identity: Span,
    /// Function, lambda or formal parameter. A formal needs a caller binding.
    pub origin: Span,
    pub parameter: bool,
    /// Alias uses and the simple forwarding calls traversed from the origin.
    pub via: Vec<Span>,
    pub captures: Vec<Span>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
pub enum Event {
    Literal(String),
    List,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct Registration {
    pub site: Span,
    pub argument: Span,
    pub callback: Callback,
    pub once: bool,
    /// Distinguishes separate registrations of the same callable.
    pub ticket: usize,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct Link {
    /// Allocation site within one activation. A reassignment to a fresh
    /// object changes the generation. Aliases keep the old allocation.
    pub allocation: Span,
    pub event: Event,
    pub write: Registration,
    pub dispatch: Span,
    pub indirect_call: Option<Span>,
    /// Declaration offset -> required truth value, for this path only.
    pub conditions: BTreeMap<usize, bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gap {
    Syntax, Control, Identity, Callback, EventKey, Escape, Mutation, Limit, Order,
}

#[derive(Debug)]
pub struct Collection {
    pub version: Version,
    pub links: Vec<Link>,
    pub transitions: Vec<Transition>,
    pub sequences: Vec<Sequence>,
    pub unresolved: Vec<(Span, Gap)>,
}

#[derive(Clone)]
enum Value {
    Object(Span),
    Callback(Callback),
    Key(String),
    Unknown,
}

#[derive(Clone)]
struct Binding {
    origin: Span,
    truth: usize,
    value: Value,
}

#[derive(Clone, Default)]
struct Path {
    last: Option<usize>,
    scopes: Vec<BTreeMap<String, Binding>>,
    guards: BTreeMap<usize, bool>,
    escaped: BTreeSet<usize>,
    destroyed: BTreeSet<usize>,
    consumed: BTreeSet<usize>,
    locks: BTreeMap<usize, Span>,
    raised: Option<Span>,
    uncertain: bool,
    writes: BTreeMap<(usize, Event), Vec<Registration>>,
}

impl Path {
    fn get(&self, name: &str) -> Option<&Binding> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn declare(&mut self, name: &str, origin: Span, value: Value) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), Binding { truth: origin.start, origin, value });
        }
    }
}

struct Scan<'a> {
    text: &'a str,
    root: Node<'a>,
    frames: Vec<usize>,
    out: Collection,
    remaining: usize,
}

fn unwrapped(mut n: Node<'_>) -> Node<'_> {
    while n.kind() == "parenthesized_expression" {
        let Some(inner) = children(n).next() else { break };
        n = inner;
    }
    n
}

fn formal(n: Node<'_>) -> Option<Node<'_>> {
    match n.kind() {
        "identifier" => Some(n),
        "required_parameter" | "optional_parameter" =>
            children(n).find(|p| p.kind() == "identifier"),
        _ => None,
    }
}

fn parameters(n: Node<'_>) -> Vec<Node<'_>> {
    if let Some(one) = n.child_by_field_name("parameter") {
        return formal(one).into_iter().collect();
    }
    n.child_by_field_name("parameters").into_iter()
        .flat_map(children).filter_map(formal).collect()
}

fn callback(node: Node<'_>, parameter: bool) -> Callback {
    Callback { identity: node.byte_range(), origin: node.byte_range(), parameter, via: vec![], captures: vec![] }
}

impl<'a> Scan<'a> {
    fn raw(&self, node: Node<'_>) -> &'a str {
        &self.text[node.byte_range()]
    }

    fn gap(&mut self, n: Node<'_>, gap: Gap) {
        self.out.unresolved.push((n.byte_range(), gap));
    }

    fn value(&mut self, path: &Path, node: Node<'_>) -> Value {
        let node = unwrapped(node);
        match node.kind() {
            "new_expression" => Value::Object(node.byte_range()),
            "array" if children(node).next().is_none() => Value::Object(node.byte_range()),
            "identifier" => {
                let Some(binding) = path.get(self.raw(node)) else { return Value::Unknown };
                let mut value = binding.value.clone();
                if let Value::Callback(c) = &mut value {
                    c.via.push(node.byte_range());
                }
                value
            }
            "string" => {
                let text = self.raw(node);
                if text.len() >= 2 && !text.contains('\\') {
                    Value::Key(text[1..text.len()-1].to_owned())
                } else {
                    Value::Unknown
                }
            }
            "arrow_function" | "function_expression" => {
                let mut closure = callback(node, false);
                if let Some(body) = node.child_by_field_name("body") {
                    let body = unwrapped(body);
                    let local: BTreeSet<_> = parameters(node).into_iter()
                        .map(|p| self.raw(p)).collect();
                    // A direct expression wrapper retains the actual lambda
                    // as well as the captured callee and argument bindings.
                    if body.kind() == "call_expression" {
                        if let Some(callee) = body.child_by_field_name("function")
                            && callee.kind() == "identifier" && !local.contains(self.raw(callee))
                        {
                            match path.get(self.raw(callee)) {
                                Some(Binding { origin, value: Value::Callback(inner), .. }) => {
                                    closure = inner.clone();
                                    closure.identity = node.byte_range();
                                    closure.captures.push(origin.clone());
                                    closure.via.extend([body.byte_range(), node.byte_range()]);
                                }
                                _ => self.gap(callee, Gap::Callback),
                            }
                        }
                        if let Some(args) = body.child_by_field_name("arguments") {
                            for arg in children(args).filter(|a| a.kind() == "identifier") {
                                if !local.contains(self.raw(arg)) {
                                    if let Some(binding) = path.get(self.raw(arg)) {
                                        closure.captures.push(binding.origin.clone());
                                    } else {
                                        self.gap(arg, Gap::Identity);
                                    }
                                }
                            }
                        }
                    } else if !matches!(body.kind(), "true" | "false" | "statement_block") {
                        self.gap(body, Gap::Callback);
                    }
                }
                Value::Callback(closure)
            }
            _ => Value::Unknown,
        }
    }

    fn escape(&mut self, path: &mut Path, node: Node<'_>) {
        if let Some(Binding { value: Value::Object(span), .. }) = path.get(self.raw(node)) {
            let start = span.start;
            path.escaped.insert(start);
            self.gap(node, Gap::Escape);
        } else if matches!(path.get(self.raw(node)).map(|b| &b.value), Some(Value::Callback(_))) {
            self.gap(node, Gap::Escape);
        }
    }

    fn call(&mut self, path: &mut Path, node: Node<'_>) {
        let (Some(function), Some(arguments)) = (
            node.child_by_field_name("function"), node.child_by_field_name("arguments"),
        ) else { return self.gap(node, Gap::Syntax) };
        let args: Vec<_> = children(arguments).collect();
        let (Some(receiver), Some(property)) = (
            function.child_by_field_name("object"), function.child_by_field_name("property"),
        ) else {
            for arg in args { self.escape(path, arg); }
            return self.gap(node, Gap::Identity);
        };
        let name = self.raw(property);
        if matches!(name, "lock" | "unlock") && args.is_empty() {
            return self.lock(path, node, receiver, name == "lock");
        }
        if self.mutate(path, node, receiver, name, &args) { return; }
        let slot = match name {
            "on" | "once" | "addListener" | "addEventListener" => Some(1),
            "push" => Some(0),
            "emit" | "dispatch" | "forEach" | "some" | "every" => None,
            _ => {
                self.escape(path, receiver);
                for arg in args { self.escape(path, arg); }
                return self.gap(node, Gap::Mutation);
            }
        };
        let iterator = matches!(name, "forEach" | "some" | "every");
        let object = if iterator && receiver.kind() != "identifier" {
            self.initializer(path, receiver)
        } else {
            self.value(path, receiver)
        };
        let Value::Object(allocation) = object else {
            // Includes imported, native and cross-language objects. Require
            // an S04 identity witness instead of matching the receiver text.
            return self.gap(receiver, Gap::Identity);
        };
        if path.destroyed.contains(&allocation.start) {
            return self.gap(receiver, Gap::Mutation);
        }
        if path.escaped.contains(&allocation.start) {
            if slot.is_none() {
                self.open_order(path, node, allocation);
            }
            return self.gap(receiver, Gap::Escape);
        }
        let event = if name == "push" || iterator {
            Event::List
        } else if let Some(key) = args.first() {
            let Value::Key(text) = self.value(path, *key) else {
                return self.gap(*key, Gap::EventKey);
            };
            Event::Literal(text)
        } else {
            return self.gap(node, Gap::EventKey);
        };
        if let Some(slot) = slot {
            let Some(arg) = args.get(slot) else { return self.gap(node, Gap::Callback) };
            if args.len() != slot + 1 { return self.gap(arguments, Gap::Mutation); }
            let Value::Callback(target) = self.value(path, *arg) else {
                return self.gap(*arg, Gap::Callback);
            };
            let write = Registration {
                site: node.byte_range(), argument: arg.byte_range(), callback: target,
                once: name == "once",
                ticket: self.out.transitions.len(),
            };
            self.register(path, allocation, event, write, name == "addEventListener");
            return;
        }
        if iterator {
            let Some(wrapper) = args.first() else { return self.gap(node, Gap::Callback) };
            let Some(first) = parameters(*wrapper).first().copied() else {
                return self.gap(*wrapper, Gap::Callback);
            };
            let Some(body) = wrapper.child_by_field_name("body").map(unwrapped) else {
                return self.gap(*wrapper, Gap::Callback);
            };
            let mode = match name {
                "some" => Read::Some,
                "every" => Read::Every,
                _ => Read::InitialLength,
            };
            return self.iterate(path, allocation, node, first, body, mode);
        }
        self.snapshot(path, allocation, event, node);
    }

    fn branch(&mut self, path: Path, node: Node<'_>, depth: usize) -> Vec<Path> {
        let (Some(condition), Some(yes)) = (
            node.child_by_field_name("condition"), node.child_by_field_name("consequence"),
        ) else { self.gap(node, Gap::Syntax); return vec![] };
        let mut test = unwrapped(condition);
        let negated = test.kind() == "unary_expression" && self.raw(test).starts_with('!');
        if negated && let Some(arg) = test.child_by_field_name("argument") {
            test = unwrapped(arg);
        }
        let Some(binding) = path.get(self.raw(test)).filter(|_| test.kind() == "identifier") else {
            self.gap(condition, Gap::Control);
            return vec![];
        };
        let key = binding.truth;
        let no = node.child_by_field_name("alternative").and_then(|n| {
            if n.kind() == "else_clause" { children(n).next() } else { Some(n) }
        });
        let mut paths = vec![];
        for (value, body) in [(true, Some(yes)), (false, no)] {
            let mut next = path.clone();
            let expected = value != negated;
            if next.guards.insert(key, expected).is_some_and(|v| v != expected) { continue; }
            if let Some(body) = body {
                paths.extend(self.statement(next, body, depth + 1));
            } else {
                paths.push(next);
            }
        }
        paths
    }

    fn statement(&mut self, mut path: Path, node: Node<'_>, depth: usize) -> Vec<Path> {
        if depth > 64 || self.remaining == 0 {
            self.gap(node, Gap::Limit);
            return vec![];
        }
        self.remaining -= 1;
        match node.kind() {
            "statement_block" | "program" => {
                path.scopes.push(BTreeMap::new());
                let mut paths = vec![path];
                for child in children(node) {
                    let mut next = vec![];
                    for state in paths {
                        next.extend(self.statement(state, child, depth + 1));
                        if next.len() > 64 {
                            self.gap(node, Gap::Limit);
                            return vec![];
                        }
                    }
                    paths = next;
                    if paths.is_empty() { break; }
                }
                for state in &mut paths { state.scopes.pop(); }
                return paths;
            }
            "if_statement" => return self.branch(path, node, depth),
            "for_in_statement" => self.live_loop(&mut path, node),
            "return_statement" | "throw_statement" => {
                for arg in children(node) { self.escape(&mut path, arg); }
                return vec![];
            }
            "function_declaration" => {
                if let Some(name) = node.child_by_field_name("name") {
                    path.declare(self.raw(name), name.byte_range(), Value::Callback(callback(node, false)));
                }
            }
            "lexical_declaration" | "variable_declaration" => {
                for declaration in children(node).filter(|d| d.kind() == "variable_declarator") {
                    let Some(name) = declaration.child_by_field_name("name")
                        .filter(|n| n.kind() == "identifier") else {
                        self.gap(declaration, Gap::Identity);
                        return vec![];
                    };
                    let initializer = declaration.child_by_field_name("value").map(unwrapped);
                    let truth = initializer.filter(|v| v.kind() == "identifier")
                        .and_then(|v| path.get(self.raw(v))).map(|b| b.truth);
                    let value = initializer.map_or(Value::Unknown, |v| self.initializer(&mut path, v));
                    path.declare(self.raw(name), name.byte_range(), value);
                    if let Some(truth) = truth
                        && let Some(binding) = path.scopes.last_mut().and_then(|scope| scope.get_mut(self.raw(name)))
                    {
                        binding.truth = truth;
                    }
                }
            }
            "expression_statement" => {
                let Some(expr) = children(node).next() else { return vec![] };
                match expr.kind() {
                    "call_expression" => self.call(&mut path, expr),
                    "assignment_expression" => {
                        let (Some(left), Some(right)) = (expr.child_by_field_name("left"),
                            expr.child_by_field_name("right")) else { return vec![] };
                        if self.assign_list(&mut path, expr, left, right) { return vec![path]; }
                        let value = self.initializer(&mut path, right);
                        let truth = path.get(self.raw(unwrapped(right))).map_or(left.start_byte(), |b| b.truth);
                        if left.kind() == "identifier" && let Some(binding) = path.scopes.iter_mut()
                            .rev().find_map(|scope| scope.get_mut(self.raw(left)))
                        {
                            *binding = Binding { origin: left.byte_range(), truth, value };
                        } else {
                            self.escape(&mut path, right);
                            self.gap(expr, Gap::Mutation);
                        }
                    }
                    _ => { self.gap(expr, Gap::Control); return vec![]; }
                }
            }
            "export_statement" => {
                if let Some(declaration) = node.child_by_field_name("declaration") {
                    return self.statement(path, declaration, depth + 1);
                }
            }
            "import_statement" | "class_declaration" | "interface_declaration"
            | "type_alias_declaration" | "empty_statement" => {}
            _ => { self.gap(node, Gap::Control); return vec![]; }
        }
        if path.raised.is_some() { vec![] } else { vec![path] }
    }
}

/// Traverse the real ArkTS syntax tree. Analyze each callable separately,
/// without assuming that two invocations share an allocation or that the
/// surrounding module has completed initialization.
pub fn extract(parsed: &Parsed) -> Result<Collection, Error> {
    crate::arkts::syntax::extract(parsed)?;
    let mut scan = Scan {
        text: parsed.source(),
        root: parsed.tree().root_node(),
        frames: vec![],
        out: Collection { version: parsed.version().clone(), links: vec![], transitions: vec![],
            sequences: vec![], unresolved: vec![] },
        remaining: 100_000,
    };
    let root = parsed.tree().root_node();
    if root.has_error() || !parsed.diagnostics().is_empty() {
        scan.gap(root, Gap::Syntax);
        return Ok(scan.out);
    }
    let mut module = Path::default();
    module.scopes.push(BTreeMap::new());
    for item in children(root) {
        let declaration = item.child_by_field_name("declaration").unwrap_or(item);
        if declaration.kind() == "function_declaration"
            && let Some(name) = declaration.child_by_field_name("name")
        {
            module.declare(scan.raw(name), name.byte_range(), Value::Callback(callback(declaration, false)));
        }
    }
    let module_functions = module.scopes[0].clone();
    scan.statement(module, root, 0);
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if scan.remaining == 0 { scan.gap(root, Gap::Limit); break; }
        if matches!(node.kind(), "function_declaration" | "method_definition"
            | "function_expression" | "arrow_function")
            && let Some(body) = node.child_by_field_name("body")
            && body.kind() == "statement_block"
        {
            let mut path = Path::default();
            // Module function declarations are hoisted. Imported names and
            // outer mutable values still require independent binding evidence.
            if node.parent().is_some_and(|p| p.kind() == "program"
                || (p.kind() == "export_statement" && p.parent() == Some(root)))
            {
                if module_functions.len() > scan.remaining {
                    scan.gap(root, Gap::Limit);
                    break;
                }
                scan.remaining -= module_functions.len();
                path.scopes.push(module_functions.clone());
            }
            path.scopes.push(BTreeMap::new());
            for arg in parameters(node) {
                path.declare(scan.raw(arg), arg.byte_range(), Value::Callback(callback(arg, true)));
            }
            scan.statement(path, body, 0);
        }
        stack.extend(children(node).rev());
    }
    Ok(scan.out)
}
