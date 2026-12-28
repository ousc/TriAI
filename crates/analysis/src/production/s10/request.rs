//! Source-backed first-send paths for synchronous ArkTS wrappers.
//! The host resolves overloads, immutable value bindings and API argument
//! positions for the pinned target. No dispatch is inferred from spelling.
use super::Error;
use crate::{arkts, nodes::{Call, Span, children}, syntax::{Parsed, Version}};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

mod code;
mod select;
pub use code::{Code, Rules};

pub enum Operand { Receiver, Argument(usize) }

pub enum Role {
    /// The host attests this call has no effects on the request or control.
    Pure,
    /// A captured dispatch or reply operation, classified by the host.
    Boundary(super::reply::Action),
    /// Boolean result meaning success when tested directly by the caller.
    /// None means the return value cannot establish success or failure.
    Write { parcel: Operand, value: usize, success_when: Option<bool> },
    Send { parcel: Operand, code: usize },
    /// Synchronous forwarding, in this file. Formal index -> actual index.
    Forward { declaration: Span, actuals: Vec<usize> },
    Fail,
}

pub struct Overload {
    pub target: String,
    pub role: Role,
}

pub trait Resolver {
    /// Only unique, stable same-version bindings. For a qualified enum
    /// expression supply the span of the declared member name.
    fn declaration(&self, version: &Version, expression: Span) -> Option<Span>;
    /// Each feasible overload gets a separate path. Empty means unresolved.
    fn calls(&self, version: &Version, call: &Call) -> Vec<Overload>;
    /// The exact token comparison in the receiver, including polarity.
    /// Return None when name binding or the compared token is uncertain.
    fn token(&self, _version: &Version, _test: Span) -> Option<(super::Interface, bool)> { None }
    /// Explicit endpoint contract for a particular return expression.
    /// A literal such as zero or false alone cannot classify the path.
    fn terminal(&self, _version: &Version, _site: Span) -> Option<super::reply::Terminal> { None }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub site: Span,
    pub writer: String,
    pub parcel: Span,
    pub expression: Span,
    /// Original caller operand after simple parameter substitution.
    pub input: Span,
    pub success_when: Option<bool>,
    pub succeeded: Option<bool>,
}

#[derive(Clone, Debug)]
pub enum Exit {
    Send { site: Span, parcel: Span, code: Code },
    Failure(Span),
    Returned(Span),
    Fallthrough,
    Unresolved(Span),
    Break(Span),
}

#[derive(Clone, Debug)]
pub struct Path {
    pub conditions: Vec<(Span, bool)>,
    pub calls: Vec<(Span, String)>,
    pub writes: Vec<Field>,
    pub dispatch: Vec<super::reply::Step>,
    pub exit: Exit,
}

impl Path {
    /// All writes remain archived, including writes to other parcels.
    pub fn request_fields(&self) -> impl Iterator<Item = &Field> {
        self.writes.iter().filter(|field|
            field.succeeded != Some(false)
                && matches!(&self.exit, Exit::Send { parcel, .. } if *parcel == field.parcel))
    }
}

#[derive(Debug)]
pub struct Analysis {
    pub version: Version,
    pub entry: Span,
    pub paths: Vec<Path>,
}

#[derive(Clone, Default)]
struct Frame<'a> {
    args: BTreeMap<usize, Node<'a>>,
    active: BTreeSet<usize>,
}

struct Scan<'a, H> {
    parsed: &'a Parsed,
    host: &'a H,
    rules: Rules,
    calls: BTreeMap<(usize, usize), Call>,
    remaining: usize,
    selector: Option<&'a super::reply::Selector>,
    decoder: Option<&'a Span>,
}

fn one(node: Node<'_>) -> Option<Node<'_>> {
    let mut parts = children(node);
    let child = parts.next()?;
    parts.next().is_none().then_some(child)
}

fn harmless(node: Node<'_>, depth: usize) -> bool {
    if depth > 48 || node.has_error() { return false; }
    match node.kind() {
        "identifier" | "number" | "string" | "true" | "false" | "null"
        | "property_identifier" | "this" | "undefined" => true,
        "parenthesized_expression" | "binary_expression" | "member_expression" =>
            children(node).all(|n| harmless(n, depth + 1)),
        "unary_expression" => node.child(0).is_some_and(|op| op.kind() != "delete")
            && children(node).all(|n| harmless(n, depth + 1)),
        _ => false,
    }
}

impl<'a, H: Resolver> Scan<'a, H> {
    fn exact(&self, span: &Span) -> Option<Node<'a>> {
        if span.is_empty() || self.parsed.source().get(span.clone()).is_none() { return None; }
        let n = self.parsed.tree().root_node().named_descendant_for_byte_range(span.start, span.end)?;
        (n.byte_range() == *span && !n.has_error() && !n.is_missing()).then_some(n)
    }

    fn declaration(&self, node: Node<'a>) -> Option<Node<'a>> {
        self.exact(&self.host.declaration(self.parsed.version(), node.byte_range())?)
    }

    fn original(&self, frame: &Frame<'a>, mut node: Node<'a>) -> Option<Node<'a>> {
        for _ in 0..=64 {
            if node.kind() == "parenthesized_expression" {
                node = one(node)?;
                continue;
            }
            if node.kind() != "identifier" { return Some(node); }
            let Some(decl) = self.declaration(node) else { return Some(node) };
            let Some(&next) = frame.args.get(&decl.start_byte()) else { return Some(node) };
            node = next;
        }
        None
    }

    fn parcel(&self, frame: &Frame<'a>, call: &Call, operand: Operand) -> Option<Span> {
        let span = match operand {
            Operand::Receiver => call.receiver.as_ref()?,
            Operand::Argument(i) => call.arguments.get(i)?,
        };
        let original = self.original(frame, self.exact(span)?)?;
        // A member declaration by itself does not identify its receiver.
        if original.kind() != "identifier" { return None; }
        self.declaration(original).map(|d| d.byte_range())
    }

    fn forward(&self, frame: &Frame<'a>, call: &Call, declaration: &Span, actuals: &[usize])
        -> Option<(Frame<'a>, Node<'a>)>
    {
        let function = self.exact(declaration)?;
        let body = function.child_by_field_name("body")?;
        if body.kind() != "statement_block" || frame.active.contains(&function.start_byte()) {
            return None;
        }
        let mut next = frame.clone();
        next.active.insert(function.start_byte());
        let params = function.child_by_field_name("parameters")?;
        if children(params).count() != actuals.len() { return None; }
        for (param, &position) in children(params).zip(actuals) {
            let name = match param.kind() {
                "identifier" => param,
                "required_parameter" => param.child_by_field_name("pattern")
                    .or_else(|| children(param).next())?,
                _ => return None,
            };
            if name.kind() != "identifier" || param.child_by_field_name("value").is_some() {
                return None;
            }
            let value = self.exact(call.arguments.get(position)?)?;
            next.args.insert(name.start_byte(), value);
        }
        Some((next, body))
    }

    fn spend(&mut self, cost: usize) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(cost).ok_or(Error::Limit)?;
        Ok(())
    }

    fn invoke(&mut self, frame: &Frame<'a>, node: Node<'a>, path: Path, depth: usize)
        -> Result<Vec<Path>, Error>
    {
        let site = node.byte_range();
        let Some(call) = self.calls.get(&(site.start, site.end)).cloned()
            .or_else(|| self.subscript_call(node)) else {
            return Ok(vec![Path { exit: Exit::Unresolved(site), ..path }]);
        };
        if call.arguments.iter().chain(call.receiver.iter())
            .any(|s| self.exact(s).is_none_or(|n| !harmless(n, 0))) {
            return Ok(vec![Path { exit: Exit::Unresolved(site), ..path }]);
        }
        let overloads = self.host.calls(self.parsed.version(), &call);
        if overloads.is_empty() {
            return Ok(vec![Path { exit: Exit::Unresolved(site), ..path }]);
        }
        let mut paths = Vec::new();
        for overload in overloads {
            self.spend(path.calls.len() + path.writes.len() + path.conditions.len() + path.dispatch.len() + 1)?;
            if overload.target.trim().is_empty() { return Err(Error::Invalid); }
            let mut p = path.clone();
            p.calls.push((site.clone(), overload.target.clone()));
            match overload.role {
                Role::Pure => {}
                Role::Boundary(action) => {
                    let resolved = self.boundary(frame, &call, action)?;
                    p.dispatch.push(super::reply::Step::Operation {
                        site: site.clone(), target: overload.target, action: resolved,
                    });
                }
                Role::Fail => p.exit = Exit::Failure(site.clone()),
                Role::Write { parcel, value, success_when } => {
                    let parcel = self.parcel(frame, &call, parcel);
                    let field = call.arguments.get(value).and_then(|s| self.exact(s));
                    if let (Some(parcel), Some(expr)) = (parcel, field) {
                        let input = self.original(frame, expr).ok_or(Error::Invalid)?;
                        p.writes.push(Field {
                            site: site.clone(), writer: overload.target, parcel,
                            expression: expr.byte_range(), input: input.byte_range(),
                            success_when, succeeded: None,
                        });
                    } else {
                        p.exit = Exit::Unresolved(site.clone());
                    }
                }
                Role::Send { parcel, code } => {
                    let parcel = self.parcel(frame, &call, parcel);
                    let arg = call.arguments.get(code).and_then(|s| self.exact(s));
                    p.exit = if let (Some(parcel), Some(expr)) = (parcel, arg) {
                        Exit::Send { site: site.clone(), parcel, code: code::evaluate(self, frame, expr) }
                    } else { Exit::Unresolved(site.clone()) };
                }
                Role::Forward { declaration, actuals } => {
                    if let Some((child, body)) = self.forward(frame, &call, &declaration, &actuals) {
                        let mut nested = self.walk(&child, body, p, depth + 1)?;
                        for branch in &mut nested {
                            if matches!(branch.exit, Exit::Returned(_)) { branch.exit = Exit::Fallthrough; }
                        }
                        paths.extend(nested);
                        continue;
                    }
                    p.exit = Exit::Unresolved(site.clone());
                }
            }
            paths.push(p);
        }
        Ok(paths)
    }

    fn walk(&mut self, frame: &Frame<'a>, node: Node<'a>, path: Path, depth: usize)
        -> Result<Vec<Path>, Error>
    {
        if depth > 64 { return Err(Error::Limit); }
        self.spend(1)?;
        let mut path = path;
        let site = node.byte_range();
        match node.kind() {
            "statement_block" => {
                let mut paths = vec![path];
                for child in children(node) {
                    let mut next = Vec::new();
                    for p in paths {
                        if matches!(p.exit, Exit::Fallthrough) {
                            next.extend(self.walk(frame, child, p, depth + 1)?);
                        } else { next.push(p); }
                    }
                    paths = next;
                    if paths.iter().all(|p| !matches!(p.exit, Exit::Fallthrough)) { break; }
                }
                return Ok(paths);
            }
            "switch_statement" => return self.switch(frame, node, path, depth),
            "break_statement" if children(node).next().is_none() => path.exit = Exit::Break(site),
            "expression_statement" | "else_clause" | "parenthesized_expression" | "await_expression" => {
                if let Some(child) = one(node) {
                    return self.walk(frame, child, path, depth + 1);
                }
                path.exit = Exit::Unresolved(site);
            }
            "if_statement" => {
                let test = node.child_by_field_name("condition").ok_or(Error::Invalid)?;
                let mut base = test;
                let mut inverted = false;
                while base.kind() == "parenthesized_expression"
                    || (base.kind() == "unary_expression" && base.child(0).is_some_and(|n| n.kind() == "!"))
                {
                    self.spend(1)?;
                    inverted ^= base.kind() == "unary_expression";
                    base = one(base).ok_or(Error::Invalid)?;
                }
                let token = self.host.token(self.parsed.version(), base.byte_range());
                let selected = self.compare(frame, base);
                let tested = if token.is_some() {
                    vec![path]
                } else if base.kind() == "call_expression" {
                    self.invoke(frame, base, path, depth)?
                } else if harmless(base, 0) {
                    vec![path]
                } else {
                    path.exit = Exit::Unresolved(test.byte_range());
                    return Ok(vec![path]);
                };
                let mut branches = vec![];
                for prior in tested {
                    if !matches!(prior.exit, Exit::Fallthrough) {
                        branches.push(prior);
                        continue;
                    }
                    self.spend(prior.calls.len() + prior.writes.len() + prior.conditions.len() + prior.dispatch.len() + 1)?;
                    for (field, outcome) in [("consequence", true), ("alternative", false)] {
                        let truth = outcome ^ inverted;
                        if matches!((base.kind(), truth), ("true", false) | ("false", true)) {
                            continue;
                        }
                        let mut p = prior.clone();
                        if let Some((interface, positive)) = &token {
                            p.dispatch.push(super::reply::Step::Token {
                                test: base.byte_range(), interface: interface.clone(), matched: *positive == truth,
                            });
                        }
                        if let Some((code, passes)) = &selected {
                            let Some(pass) = passes else {
                                p.exit = Exit::Unresolved(base.byte_range());
                                branches.push(p);
                                break;
                            };
                            if *pass != truth { continue; }
                            p.dispatch.push(super::reply::Step::Code {
                                test: base.byte_range(), value: code.clone(),
                                selected: self.selector.is_some_and(|s| code.value == Some(s.transaction)),
                            });
                        }
                        p.conditions.push((test.byte_range(), outcome));
                        if let Some(write) = p.writes.last_mut().filter(|w| w.site == base.byte_range()) {
                            write.succeeded = write.success_when.map(|positive| positive == truth);
                        }
                        if let Some(body) = node.child_by_field_name(field) {
                            branches.extend(self.walk(frame, body, p, depth + 1)?);
                        } else { branches.push(p); }
                    }
                }
                return Ok(branches);
            }
            "return_statement" | "throw_statement" => {
                let exit = if node.kind() == "throw_statement" { Exit::Failure(site) }
                    else { Exit::Returned(site) };
                if let Some(expr) = one(node) {
                    let mut paths = self.walk(frame, expr, path, depth + 1)?;
                    for p in &mut paths {
                        if matches!(p.exit, Exit::Fallthrough) { p.exit = exit.clone(); }
                    }
                    return Ok(paths);
                }
                path.exit = exit;
            }
            "lexical_declaration" => {
                let mut paths = vec![path];
                for var in children(node) {
                    let Some(value) = var.child_by_field_name("value") else { continue };
                    let mut next = Vec::new();
                    for p in paths {
                        if matches!(p.exit, Exit::Fallthrough) {
                            next.extend(self.walk(frame, value, p, depth + 1)?);
                        } else { next.push(p); }
                    }
                    paths = next;
                }
                return Ok(paths);
            }
            "call_expression" => return self.invoke(frame, node, path, depth),
            "empty_statement" => {}
            _ if harmless(node, 0) => {}
            _ => path.exit = Exit::Unresolved(site),
        }
        Ok(vec![path])
    }
}

/// Enumerate source paths up to the first send or a pre-send exit. A send
/// site identifies a request candidate, never a successful transmission.
pub fn analyze(parsed: &Parsed, entry: Span, rules: Rules, host: &impl Resolver)
    -> Result<Analysis, Error>
{
    selected(parsed, entry, rules, host, None, None)
}

/// Evaluate one original transaction operand. For wrapper parameters the
/// caller subscribes to the actual expression, never the formal's spelling.
pub(super) fn transaction(parsed: &Parsed, operand: &Span, rules: Rules, host: &impl Resolver)
    -> Result<Code, Error>
{
    if rules.first > rules.maximum { return Err(Error::Invalid); }
    let scan = Scan { parsed, host, rules, remaining: 0, selector: None,
        decoder: None, calls: BTreeMap::new() };
    let node = scan.exact(operand).ok_or(Error::Invalid)?;
    Ok(code::evaluate(&scan, &Frame::default(), node))
}

pub(super) fn selected(parsed: &Parsed, entry: Span, rules: Rules, host: &impl Resolver,
    selector: Option<&super::reply::Selector>, decoder: Option<&Span>) -> Result<Analysis, Error>
{
    if rules.first > rules.maximum { return Err(Error::Invalid); }
    let syntax = arkts::syntax::extract(parsed).map_err(|_| Error::Decode)?;
    let mut scan = Scan {
        parsed, host, rules, remaining: 100_000, selector, decoder,
        calls: syntax.calls.into_iter().map(|c| ((c.full.start, c.full.end), c)).collect(),
    };
    let function = scan.exact(&entry).ok_or(Error::Invalid)?;
    if let Some(parameter) = selector.and_then(|s| s.parameter.as_ref()) {
        let name = scan.exact(parameter).ok_or(Error::Invalid)?;
        let params = function.child_by_field_name("parameters").ok_or(Error::Invalid)?;
        if name.kind() != "identifier" || !children(params).any(|p| p == name
            || (p.kind() == "required_parameter" && children(p).next() == Some(name)))
        {
            return Err(Error::Invalid);
        }
    }
    let body = function.child_by_field_name("body").ok_or(Error::Invalid)?;
    if body.kind() != "statement_block" { return Err(Error::Invalid); }
    let mut frame = Frame::default();
    frame.active.insert(entry.start);
    let path = Path { conditions: vec![], calls: vec![], writes: vec![], dispatch: vec![], exit: Exit::Fallthrough };
    let paths = scan.walk(&frame, body, path, 0)?;
    Ok(Analysis { version: parsed.version().clone(), entry, paths })
}

/// Independently decode the actual AST expression (input & mask) >>> shift.
/// The proposal can locate operands but cannot supply an operator or value.
pub(super) fn decode(parsed: &Parsed, host: &impl Resolver, rules: Rules,
    selector: &super::reply::Selector, decoder: &Span, mask: &Span, shift: &Span) -> Option<u32>
{
    let scan = Scan { parsed, host, rules, remaining: 0, selector: None,
        decoder: None, calls: BTreeMap::new() };
    let parts = |node: Node<'_>, op: &str| {
        if node.kind() != "binary_expression" || node.child_by_field_name("operator")?.kind() != op {
            return None;
        }
        Some((node.child_by_field_name("left")?.byte_range(),
            node.child_by_field_name("right")?.byte_range()))
    };
    let (left, rhs) = parts(scan.exact(decoder)?, ">>>")?;
    let (input, bits) = parts(scan.original(&Frame::default(), scan.exact(&left)?)?, "&")?;
    if &rhs != shift || &bits != mask || scan.declaration(scan.exact(&input)?)?.byte_range()
        != *selector.parameter.as_ref()?
    {
        return None;
    }
    let frame = Frame::default();
    let mask = code::evaluate(&scan, &frame, scan.exact(mask)?).value?;
    let shift = code::evaluate(&scan, &frame, scan.exact(shift)?).value?;
    if shift >= 32 || mask >> shift == 0 { return None; }
    Some((selector.transaction & mask) >> shift)
}
