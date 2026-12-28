//! S12 declaration intake. Read actual ArkTS expressions and the host's
//! archived deployment topology. The latter maps bootstrap endpoints to
//! clusters; it does not supply calls, subscriptions or message edges.
//! All offsets are original UTF-8 byte ranges. No success is inferred from
//! an awaited expression, and no local task is a broker delivery.
use super::observation::Id;
use crate::{
    nodes::{Span, children},
    runtime::Report,
    syntax::{Parsed, Version},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;
use triai_core::package::Nat;
pub mod routing;
pub mod attempts;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Topology {
    source: Id,
    service: String,
    brokers: Vec<Broker>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Broker {
    endpoint: String,
    cluster: String,
    namespace: String,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Error { Unauthorized, Topology, Source, Grammar, Limit }

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Gap { Control, Binding, Capture, UnmappedBroker, DynamicOption, Unsupported }

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Domain {
    pub deployment: Nat,
    pub cluster: String,
    pub namespace: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Text {
    pub value: String,
    pub span: Span,
}

/// An expression has not been evaluated. Do not substitute the server's
/// default for it or compare it by spelling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OptionValue {
    Absent,
    Literal(Text),
    Dynamic(Span),
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Handler {
    pub argument: Span,
    pub entry: Span,
    /// Captured identifier use and the immutable declaration it resolves to.
    pub captures: Vec<(Span, Span)>,
    pub unresolved: Vec<Span>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Submission {
    pub call: Span,
    pub awaited: bool,
    pub result_binding: Option<Span>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Task {
    pub id: Id,
    pub queue_id: Id,
    pub executor: Span,
    /// A constructor-local queue or an explicitly passed queue allocation.
    pub queue: Span,
    pub submit: Submission,
    pub callback: Handler,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Send {
    pub id: Id,
    pub batch: Id,
    pub position: usize,
    pub producer: Span,
    pub submit: Submission,
    pub domain: Domain,
    pub topic: Text,
    pub message: Span,
    pub key: OptionValue,
    pub partition: OptionValue,
    pub payload: Span,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Subscription {
    pub id: Id,
    pub site: Span,
    pub topic: Text,
    pub pattern: bool,
    pub filter: OptionValue,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Consumer {
    pub id: Id,
    pub allocation: Span,
    pub domain: Domain,
    pub group: Text,
    pub subscriptions: Vec<Subscription>,
    pub entries: Vec<(Span, Handler)>,
    pub batch_entries: BTreeSet<usize>,
}

#[derive(Debug)]
pub struct Collection {
    pub topology: Report,
    pub version: Version,
    pub service: String,
    pub tasks: Vec<Task>,
    pub sends: Vec<Send>,
    pub consumers: Vec<Consumer>,
    pub gaps: Vec<(Span, Gap)>,
}

#[derive(Clone)]
enum Binding {
    Executor(Span, Span),
    Queue(Span),
    Client(Domain),
    Producer(Domain, Span),
    Consumer(usize),
    Handler(std::sync::Arc<Handler>),
    Other,
}

type Names = BTreeMap<String, (Span, Binding)>;

struct Scan<'a> {
    text: &'a str,
    domains: BTreeMap<String, Domain>,
    scope: Id,
    out: Collection,
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

fn child<'a>(n: Node<'a>, field: &'static str) -> Result<Node<'a>, Gap> {
    n.child_by_field_name(field).ok_or(Gap::Unsupported)
}

fn arguments(n: Node<'_>) -> Result<Vec<Node<'_>>, Gap> {
    let args = child(n, "arguments")?;
    if args.kind() != "arguments" { return Err(Gap::Unsupported); }
    Ok(children(args).collect())
}

impl<'a> Scan<'a> {
    fn raw(&self, n: Node<'_>) -> &'a str { &self.text[n.byte_range()] }

    fn id(&self, domain: &[u8], site: &Span, index: usize) -> Id {
        Sha256::new().chain_update(domain).chain_update(self.scope)
            .chain_update((site.start as u64).to_be_bytes())
            .chain_update((site.end as u64).to_be_bytes())
            .chain_update((index as u64).to_be_bytes()).finalize().into()
    }

    fn literal(&self, n: Node<'_>) -> Result<Text, Gap> {
        let raw = self.raw(n);
        if n.kind() != "string" || raw.len() < 2 || raw.contains('\\') {
            return Err(Gap::DynamicOption);
        }
        Ok(Text { value: raw[1..raw.len()-1].to_owned(), span: n.byte_range() })
    }

    fn required(&self, n: Node<'_>) -> Result<Text, Gap> {
        let value = self.literal(n)?;
        if !valid(&value.value) { return Err(Gap::DynamicOption); }
        Ok(value)
    }

    // Reject spreads, computed properties and repeated options: all can
    // override an earlier value. Never pick the first occurrence by regex.
    fn fields<'t>(&self, n: Node<'t>) -> Result<BTreeMap<String, Node<'t>>, Gap> {
        if n.kind() != "object" { return Err(Gap::DynamicOption); }
        let mut map = BTreeMap::new();
        for item in children(n) {
            let (key, value) = match item.kind() {
                "pair" => (child(item, "key")?, child(item, "value")?),
                "shorthand_property_identifier" => (item, item),
                _ => return Err(Gap::DynamicOption),
            };
            let name = match key.kind() {
                "string" => self.literal(key)?.value,
                "property_identifier" | "identifier" | "shorthand_property_identifier" =>
                    self.raw(key).to_owned(),
                _ => return Err(Gap::DynamicOption),
            };
            if map.insert(name, value).is_some() { return Err(Gap::DynamicOption); }
        }
        Ok(map)
    }

    fn option(&self, n: Option<&Node<'_>>, numeric: bool) -> OptionValue {
        let Some(n) = n else { return OptionValue::Absent };
        if !numeric && let Ok(t) = self.literal(*n) { return OptionValue::Literal(t); }
        if numeric && n.kind() == "number" && self.raw(*n).bytes().all(|b| b.is_ascii_digit()) {
            return OptionValue::Literal(Text { value: self.raw(*n).into(), span: n.byte_range() });
        }
        OptionValue::Dynamic(n.byte_range())
    }

    fn handler(&self, arg: Node<'_>, names: &Names) -> Result<Handler, Gap> {
        let entry = match arg.kind() {
            "identifier" | "shorthand_property_identifier" => {
                let Some((_, Binding::Handler(saved))) = names.get(self.raw(arg)) else {
                    return Err(Gap::Binding);
                };
                let mut copy = saved.as_ref().clone();
                copy.argument = arg.byte_range();
                return Ok(copy);
            }
            "arrow_function" | "function_expression" | "function_declaration" => arg.byte_range(),
            _ => return Err(Gap::Binding),
        };
        let mut handler = Handler {
            argument: arg.byte_range(), entry, captures: vec![], unresolved: vec![],
        };
        let mut locals = BTreeSet::new();
        if let Some(name) = arg.child_by_field_name("name") { locals.insert(self.raw(name)); }
        if let Some(param) = arg.child_by_field_name("parameter") { locals.insert(self.raw(param)); }
        if let Some(params) = arg.child_by_field_name("parameters") {
            for parameter in children(params) {
                let id = if parameter.kind() == "identifier" { Some(parameter) }
                    else { children(parameter).find(|n| n.kind() == "identifier") };
                if let Some(id) = id { locals.insert(self.raw(id)); }
                else { handler.unresolved.push(parameter.byte_range()); }
            }
        }
        let mut pending = vec![child(arg, "body")?];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "identifier" | "shorthand_property_identifier" if !locals.contains(self.raw(node)) => {
                    if let Some((decl, _)) = names.get(self.raw(node)) {
                        handler.captures.push((node.byte_range(), decl.clone()));
                    } else { handler.unresolved.push(node.byte_range()); }
                }
                "arrow_function" | "function_expression" | "function_declaration"
                | "lexical_declaration" | "variable_declaration" | "this" => {
                    handler.unresolved.push(node.byte_range());
                    if matches!(node.kind(), "lexical_declaration" | "variable_declaration") {
                        for decl in children(node) {
                            if let Some(name) = decl.child_by_field_name("name") {
                                locals.insert(self.raw(name));
                            }
                        }
                    }
                }
                _ => pending.extend(children(node).rev()),
            }
        }
        Ok(handler)
    }

    fn entry(&mut self, arg: Node<'_>, names: &Names) -> Result<Handler, Gap> {
        let handler = self.handler(arg, names)?;
        for span in &handler.unresolved { self.out.gaps.push((span.clone(), Gap::Capture)); }
        Ok(handler)
    }

    fn constructor(&self, expr: Node<'_>, names: &Names) -> Result<Binding, Gap> {
        let args = arguments(expr)?;
        match (self.raw(child(expr, "constructor")?), args.as_slice()) {
            ("Queue", []) => Ok(Binding::Queue(expr.byte_range())),
            ("Executor", []) => Ok(Binding::Executor(expr.byte_range(), expr.byte_range())),
            ("Executor", [queue]) => {
                let Some((_, Binding::Queue(span))) = names.get(self.raw(*queue)) else {
                    return Err(Gap::Binding);
                };
                Ok(Binding::Executor(expr.byte_range(), span.clone()))
            }
            ("Kafka", [config]) => {
                let fields = self.fields(*config)?;
                let brokers = fields.get("brokers").ok_or(Gap::UnmappedBroker)?;
                if brokers.kind() != "array" { return Err(Gap::UnmappedBroker); }
                let mut domain = None;
                for address in children(*brokers) {
                    let endpoint = self.required(address)?;
                    let matched = self.domains.get(&endpoint.value).ok_or(Gap::UnmappedBroker)?;
                    if domain.is_some_and(|prior| prior != matched) { return Err(Gap::UnmappedBroker); }
                    domain = Some(matched);
                }
                Ok(Binding::Client(domain.ok_or(Gap::UnmappedBroker)?.clone()))
            }
            _ => Err(Gap::Unsupported),
        }
    }

    fn call(&mut self, expr: Node<'_>, names: &Names, submit: Submission) -> Result<Binding, Gap> {
        let function = child(expr, "function")?;
        let receiver = child(function, "object")?;
        if receiver.kind() != "identifier" { return Err(Gap::Binding); }
        let (_, owner) = names.get(self.raw(receiver)).ok_or(Gap::Binding)?;
        let method = self.raw(child(function, "property")?);
        let args = arguments(expr)?;
        match (owner, method, args.as_slice()) {
            (Binding::Executor(executor, queue), "submit" | "execute", [arg]) => {
                let callback = self.entry(*arg, names)?;
                let id = self.id(b"triai-task-site/1", &submit.call, 0);
                let queue_id = self.id(b"triai-local-queue/1", queue, 0);
                self.out.tasks.push(Task { id, queue_id, executor: executor.clone(), queue: queue.clone(),
                    submit, callback });
            }
            (Binding::Client(domain), "producer", []) =>
                return Ok(Binding::Producer(domain.clone(), expr.byte_range())),
            (Binding::Client(domain), "consumer", [config]) => {
                let options = self.fields(*config)?;
                let group = self.required(*options.get("groupId").ok_or(Gap::DynamicOption)?)?;
                let index = self.out.consumers.len();
                let id = self.id(b"triai-consumer/1", &expr.byte_range(), 0);
                self.out.consumers.push(Consumer { id, allocation: expr.byte_range(), domain: domain.clone(),
                    group, subscriptions: vec![], entries: vec![], batch_entries: BTreeSet::new() });
                return Ok(Binding::Consumer(index));
            }
            (Binding::Producer(domain, producer), "send", [config]) => {
                let options = self.fields(*config)?;
                let topic = self.required(*options.get("topic").ok_or(Gap::DynamicOption)?)?;
                let messages = options.get("messages").ok_or(Gap::DynamicOption)?;
                if messages.kind() != "array" { return Err(Gap::DynamicOption); }
                for (index, item) in children(*messages).enumerate() {
                    let fields = self.fields(item)?;
                    let payload = fields.get("value").ok_or(Gap::DynamicOption)?.byte_range();
                    self.out.sends.push(Send {
                        id: self.id(b"triai-message-site/1", &submit.call, index),
                        batch: self.id(b"triai-send-batch/1", &submit.call, 0),
                        position: index,
                        producer: producer.clone(), submit: submit.clone(), domain: domain.clone(),
                        topic: topic.clone(), message: item.byte_range(), key: self.option(fields.get("key"), false),
                        partition: self.option(fields.get("partition"), true), payload,
                    });
                }
            }
            (Binding::Consumer(index), "subscribe", [config]) => {
                let options = self.fields(*config)?;
                let filter = self.option(options.get("filter"), false);
                let topics = match (options.get("topic"), options.get("topics")) {
                    (Some(topic), None) => vec![*topic],
                    (None, Some(array)) if array.kind() == "array" => children(*array).collect(),
                    _ => return Err(Gap::DynamicOption),
                };
                if topics.is_empty() { return Err(Gap::DynamicOption); }
                for (ordinal, item) in topics.into_iter().enumerate() {
                    let pattern = item.kind() == "regex";
                    let topic = if pattern { Text { value: self.raw(item).into(), span: item.byte_range() } }
                        else { self.required(item)? };
                    let id = self.id(b"triai-subscription/1", &expr.byte_range(), ordinal);
                    self.out.consumers[*index].subscriptions.push(Subscription {
                        id, site: expr.byte_range(), topic, pattern, filter: filter.clone(),
                    });
                }
            }
            (Binding::Consumer(index), "run", [config]) => {
                let options = self.fields(*config)?;
                let arg = match (options.get("eachMessage"), options.get("eachBatch")) {
                    (Some(arg), None) | (None, Some(arg)) => *arg,
                    _ => return Err(Gap::DynamicOption),
                };
                let handler = self.entry(arg, names)?;
                let consumer = &mut self.out.consumers[*index];
                if options.contains_key("eachBatch") {
                    consumer.batch_entries.insert(consumer.entries.len());
                }
                consumer.entries.push((expr.byte_range(), handler));
            }
            _ => return Err(Gap::Unsupported),
        }
        Ok(Binding::Other)
    }

    fn expression(&mut self, expr: Node<'_>, names: &Names, binding: Option<Span>) -> Result<Binding, Gap> {
        let awaited = expr.kind() == "await_expression";
        let expr = if awaited { children(expr).next().ok_or(Gap::Unsupported)? } else { expr };
        match expr.kind() {
            "new_expression" => self.constructor(expr, names),
            "call_expression" => self.call(expr, names, Submission {
                call: expr.byte_range(), awaited, result_binding: binding,
            }),
            "identifier" => names.get(self.raw(expr)).map(|(_, v)| v.clone()).ok_or(Gap::Binding),
            "arrow_function" | "function_expression" =>
                Ok(Binding::Handler(self.handler(expr, names)?.into())),
            _ => Ok(Binding::Other),
        }
    }

    fn block(&mut self, block: Node<'_>, mut names: Names, depth: usize) {
        if depth >= 24 { self.out.gaps.push((block.byte_range(), Gap::Control)); return; }
        for item in children(block) {
            let item = item.child_by_field_name("declaration").unwrap_or(item);
            match item.kind() {
                "lexical_declaration" if self.raw(item).starts_with("const") => {
                    for decl in children(item).filter(|d| d.kind() == "variable_declarator") {
                        let Some(name) = decl.child_by_field_name("name").filter(|n| n.kind() == "identifier")
                            else { self.out.gaps.push((decl.byte_range(), Gap::Binding)); return };
                        let result = child(decl, "value").and_then(|v| self.expression(v, &names, Some(name.byte_range())));
                        let value = result.unwrap_or_else(|gap| {
                            self.out.gaps.push((decl.byte_range(), gap));
                            Binding::Other
                        });
                        names.insert(self.raw(name).into(), (name.byte_range(), value));
                    }
                }
                "expression_statement" => {
                    if let Some(expr) = children(item).next()
                        && let Err(gap) = self.expression(expr, &names, None)
                    {
                        self.out.gaps.push((expr.byte_range(), gap));
                    }
                }
                "function_declaration" => {
                    if let Some(name) = item.child_by_field_name("name") {
                        let binding = self.handler(item, &names)
                            .map(|handler| Binding::Handler(handler.into())).unwrap_or(Binding::Other);
                        names.insert(self.raw(name).into(), (name.byte_range(), binding));
                    }
                    if let Some(body) = item.child_by_field_name("body") {
                        let mut inner = names.clone();
                        if let Some(params) = item.child_by_field_name("parameters") {
                            for parameter in children(params) {
                                if let Some(id) = children(parameter).find(|n| n.kind() == "identifier") {
                                    inner.insert(self.raw(id).into(), (id.byte_range(), Binding::Other));
                                } else {
                                    inner.clear();
                                    self.out.gaps.push((parameter.byte_range(), Gap::Binding));
                                }
                            }
                        }
                        self.block(body, inner, depth + 1);
                    }
                }
                "import_statement" | "empty_statement" | "type_alias_declaration" => {}
                "return_statement" | "throw_statement" => break,
                _ => { self.out.gaps.push((item.byte_range(), Gap::Control)); break; }
            }
        }
    }
}

/// The importer authenticates the declaration against this exact source
/// occurrence. A runtime event or coverage report cannot supply topology.
pub fn extract(parsed: &Parsed, report: &Report, authorize: impl FnOnce(&Report, &Version) -> bool)
    -> Result<Collection, Error>
{
    if !authorize(report, parsed.version()) { return Err(Error::Unauthorized); }
    if parsed.source().len() > 8 * 1024 * 1024 || report.excerpt().len() > 1024 * 1024 {
        return Err(Error::Limit);
    }
    let topology: Topology = report.declaration().map_err(|_| Error::Topology)?;
    if !valid(&topology.service) { return Err(Error::Topology); }
    let source: Id = Sha256::digest(parsed.source().as_bytes()).into();
    if topology.source != source { return Err(Error::Source); }
    crate::arkts::syntax::extract(parsed).map_err(|_| Error::Grammar)?;
    let root = parsed.tree().root_node();
    if root.has_error() || !parsed.diagnostics().is_empty() { return Err(Error::Grammar); }
    let header = report.header();
    let mut domains = BTreeMap::new();
    for broker in topology.brokers {
        if !valid(&broker.endpoint) || !valid(&broker.cluster) || !valid(&broker.namespace)
            || domains.insert(broker.endpoint, Domain {
                deployment: header.deployment.clone(), cluster: broker.cluster, namespace: broker.namespace,
            }).is_some()
        {
            return Err(Error::Topology);
        }
    }
    let bytes = serde_json::to_vec(&("triai-submission-scope/1", &header.build, &header.deployment,
        &topology.service, &parsed.version().file, &parsed.version().revision, source,
        <Id>::from(Sha256::digest(report.excerpt())))).map_err(|_| Error::Topology)?;
    let mut scan = Scan {
        text: parsed.source(), domains, scope: Sha256::digest(bytes).into(),
        out: Collection { topology: report.clone(), version: parsed.version().clone(),
            service: topology.service, tasks: vec![], sends: vec![], consumers: vec![], gaps: vec![] },
    };
    scan.block(root, Names::new(), 0);
    Ok(scan.out)
}
