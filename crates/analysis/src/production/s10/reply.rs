//! Source paths for a particular transaction. Receiver and client analyses
//! are intentionally independent: no step here proves transport or delivery.
use super::{Error, Interface, request::{self, Code, Exit, Path, Resolver, Rules}};
use crate::{nodes::Span, syntax::{Parsed, Version}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode { OneWay, Synchronous, Asynchronous }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terminal { Reject, LocalDefault }

#[derive(Debug)]
pub struct Selector {
    pub transaction: u32,
    pub interface: Interface,
    pub mode: Mode,
    /// Receiver's immutable incoming code parameter, None for client analysis.
    pub parameter: Option<Span>,
}

/// Exact source ranges of a jump-table pair or registration call for the
/// resolved table instance. Entries are supplied by the same pinned resolver.
pub struct Entry {
    pub site: Span,
    pub key: Span,
    pub handler: Span,
}

pub enum Index {
    Argument(usize),
    Subscript,
}

pub enum Action {
    Handler,
    Table { selector: Index, entries: Vec<Entry> },
    Encode { value: usize },
    Decode,
    Send { code: usize },
    Callback,
    Reject,
    LocalDefault,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub site: Span,
    pub code: Code,
    pub reference: Span,
    pub declaration: Option<Span>,
}

#[derive(Debug, Clone)]
pub enum Resolved {
    Handler,
    Table { entries: Vec<Candidate> },
    Encode(Span),
    Decode,
    Send(Code),
    Callback,
    Reject,
    LocalDefault,
    Unknown,
}

#[derive(Debug, Clone)]
pub enum Step {
    Token { test: Span, interface: Interface, matched: bool },
    Code { test: Span, value: Code, selected: bool },
    Operation { site: Span, target: String, action: Resolved },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    OneWay,
    Synchronous,
    Callback,
    Rejected,
    LocalDefault,
    BeforeSend,
    Incomplete,
    Conflict,
}

#[derive(Debug)]
pub struct Route {
    pub path: Path,
    pub outcome: Outcome,
}

#[derive(Debug)]
pub struct Analysis {
    pub version: Version,
    pub entry: Span,
    pub selector: Selector,
    pub routes: Vec<Route>,
}

fn classify(path: &Path, selector: &Selector, contract: Option<Terminal>) -> Outcome {
    use Outcome::*;
    let receiving = selector.parameter.is_some();
    let mut token = None;
    let mut selected = false;
    let mut handler = false;
    let mut sent = false;
    let mut reply = false;
    let mut terminal = None;
    for step in &path.dispatch {
        if terminal.is_some() { return Conflict; }
        match step {
            Step::Token { interface, matched, .. } => {
                if !receiving || *interface != selector.interface || handler
                    || token.is_some_and(|prior| prior != *matched)
                {
                    return Conflict;
                }
                token = Some(*matched);
            }
            Step::Code { selected: true, .. } => {
                if token != Some(true) { return Incomplete; }
                selected = true;
            }
            Step::Code { .. } => {}
            Step::Operation { action, .. } => match action {
                Resolved::Handler => {
                    if !selected || token != Some(true) || handler { return Incomplete; }
                    handler = true;
                }
                Resolved::Table { entries } => {
                    if token != Some(true) || handler || entries.iter().any(|e| e.code.value.is_none()) {
                        return Incomplete;
                    }
                    let mut matches = entries.iter().filter(|e| e.code.value == Some(selector.transaction));
                    let Some(entry) = matches.next() else { return Incomplete };
                    if entry.declaration.is_none() || matches.next().is_some() { return Incomplete; }
                    handler = true;
                }
                Resolved::Send(code) => {
                    if code.value.is_none() { return Incomplete; }
                    if receiving || sent || code.value != Some(selector.transaction) { return Conflict; }
                    sent = true;
                }
                Resolved::Encode(_) | Resolved::Decode => {
                    if selector.mode != Mode::Synchronous
                        || matches!(action, Resolved::Encode(_)) != receiving
                        || !(handler || sent)
                    {
                        return Conflict;
                    }
                    reply = true;
                }
                Resolved::Callback => {
                    if selector.mode != Mode::Asynchronous || !(handler || sent) { return Conflict; }
                    terminal = Some(Callback);
                }
                Resolved::Reject => {
                    if (!receiving && !sent) || reply { return Conflict; }
                    terminal = Some(Rejected);
                }
                Resolved::LocalDefault => {
                    if receiving || reply { return Conflict; }
                    terminal = Some(LocalDefault);
                }
                Resolved::Unknown => return Incomplete,
            },
        }
    }
    if matches!(path.exit, Exit::Unresolved(_) | Exit::Break(_) | Exit::Send { .. }) {
        return Incomplete;
    }
    if let Some(contract) = contract {
        let outcome = match contract {
            Terminal::Reject if receiving || sent => Rejected,
            Terminal::LocalDefault if !receiving => LocalDefault,
            _ => return Conflict,
        };
        if reply || terminal.is_some_and(|previous| previous != outcome) { return Conflict; }
        return outcome;
    }
    if let Some(outcome) = terminal { return outcome; }
    if !receiving && !sent && matches!(path.exit, Exit::Failure(_) | Exit::Returned(_)) {
        return BeforeSend;
    }
    if matches!(path.exit, Exit::Failure(_)) { return Incomplete; }
    if selector.mode == Mode::OneWay && (handler || sent) { return OneWay; }
    if reply { return Synchronous; }
    Incomplete
}

/// Resolve a specific sender or receiver entry. In this analysis use
/// Role::Boundary(Action::Send) at the send site to continue into decoding.
/// A plain request-only Role::Send stops the path and remains incomplete.
pub fn analyze(parsed: &Parsed, entry: Span, rules: Rules, host: &impl Resolver,
    selector: Selector) -> Result<Analysis, Error>
{
    selected(parsed, entry, rules, host, selector, None)
}

pub(super) fn selected(parsed: &Parsed, entry: Span, rules: Rules, host: &impl Resolver,
    selector: Selector, decoder: Option<&Span>) -> Result<Analysis, Error>
{
    if selector.transaction > rules.maximum { return Err(Error::Invalid); }
    let result = request::selected(parsed, entry, rules, host, Some(&selector), decoder)?;
    let routes = result.paths.into_iter().map(|path| {
        let contract = match &path.exit {
            Exit::Returned(site) => host.terminal(parsed.version(), site.clone()),
            _ => None,
        };
        Route { outcome: classify(&path, &selector, contract), path }
    }).collect();
    Ok(Analysis { version: result.version, entry: result.entry, selector, routes })
}
