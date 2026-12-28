//! Source-bound proposal language. The host selects a scene and an ordered
//! table of visible byte slices for one frozen request. Nothing in a response
//! names a file, grants a capability, executes code or records a judgement.
//!
//! Wire example for S02, with absolute, half-open byte ranges:
//! {"scene":"S02","answer":{"kind":"candidate","operator":"return_value",
//! "arguments":[{"slice":0,"start":7,"end":8},{"slice":1,"start":31,"end":34}],
//! "conditions":[]}}
//! Arguments are ordered as in the operator schema. They point to evidence,
//! never to code to execute. Semantic validation belongs to the host.

use super::registry::Scene;
use serde::Deserialize;

const MAX_RESPONSE: usize = 16 * 1024;
const MAX_CONDITIONS: usize = 16;

#[derive(Debug, Clone, Copy)]
pub struct Operator {
    pub name: &'static str,
    pub parameters: &'static [&'static str],
}

macro_rules! operators {
    ($($name:literal => [$($role:literal),+]),+ $(,)?) => {
        &[$(Operator { name: $name, parameters: &[$($role),+] }),+]
    };
}

/// Positional parameter names are part of the prompt and verifier contract.
/// A shared operator name does not grant permission to switch scenes.
pub fn schema(scene: &str) -> Option<&'static [Operator]> {
    Some(match scene.parse::<Scene>().ok()? {
        Scene::S01 => operators![
            "path" => ["base", "component", "output"],
            "target" => ["variable", "branch", "target"],
        ],
        Scene::S02 => operators![
            "return_value" => ["parameter", "return"],
            "field_write" => ["parameter", "field"],
            "forward" => ["parameter", "call_site"],
        ],
        Scene::S03 => operators![
            "substitute" => ["input", "template", "output"],
            "rename" => ["input", "rule", "output"],
        ],
        Scene::S04 => operators![
            "slot" => ["table", "index", "target", "lifetime"],
            "unpack" => ["input", "bit_pattern", "output", "failure_exit"],
        ],
        Scene::S05 => operators![
            "name" => ["context", "prefix", "property"],
            "convert" => ["input", "type_guard", "output"],
        ],
        Scene::S06 => operators![
            "transition" => ["before", "event", "after"],
            "interleave" => ["register", "repeat", "unregister", "dispatch"],
        ],
        Scene::S07 => operators![
            "select" => ["path", "filter", "entry"],
            "instantiate" => ["factory", "instance", "exit"],
        ],
        Scene::S08 => operators![
            "length" => ["field", "scale", "offset"],
            "codec" => ["writer", "wire_field", "reader"],
            "discard" => ["field", "branch"],
        ],
        Scene::S09 => operators![
            "rewrite" => ["request", "rule", "path"],
            "route" => ["key", "precedence", "handler", "exit"],
        ],
        Scene::S10 => operators![
            "service" => ["proxy", "key", "service"],
            "decode" => ["transaction", "mask", "shift", "handler"],
        ],
        Scene::S11 => operators![
            "generation" => ["handle", "allocation", "release"],
            "interval" => ["resource", "offset", "length", "lifetime"],
        ],
        Scene::S12 => operators![
            "key" => ["input", "transform", "output"],
            "delivery" => ["message", "attempt", "consumer"],
        ],
        Scene::S13 => operators![
            "migrate" => ["before", "action", "after"],
            "identifier" => ["logical", "naming_rule", "physical"],
            "column" => ["field", "converter", "column"],
        ],
        Scene::S14 => operators![
            "alias" => ["mention", "concept"],
            "supports" => ["quotation", "subject", "claim"],
            "opposes" => ["quotation", "subject", "claim"],
            "rationale" => ["quotation", "decision", "alternative", "assumption"],
        ],
        Scene::S15 => operators![
            "correspondence" => ["old", "new", "use_site"],
            "alternative" => ["old", "use_site", "replacement", "constraint"],
        ],
    })
}

/// Only material already made visible by the host. A slice starts at an
/// absolute offset in its archived object, not at the beginning of the file.
#[derive(Clone, Copy)]
pub struct Slice<'a> {
    pub start: u64,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub slice: usize,
    pub start: u64,
    pub end: u64,
}

impl Span {
    fn resolve<'a>(self, visible: &[Slice<'a>]) -> Result<&'a [u8], Error> {
        let source = visible.get(self.slice).ok_or(Error::OutOfBounds)?;
        let offset = |absolute: u64| {
            absolute.checked_sub(source.start)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(Error::OutOfBounds)
        };
        source.bytes.get(offset(self.start)?..offset(self.end)?)
            .filter(|bytes| !bytes.is_empty())
            .ok_or(Error::OutOfBounds)
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Predicate {
    Equal,
    NotEqual,
    LessThan,
    LessOrEqual,
    Contains,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub predicate: Predicate,
    pub left: Span,
    pub right: Span,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    MissingInput,
    Ambiguous,
    Unsupported,
    BudgetExhausted,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Candidate {
        operator: String,
        arguments: Vec<Span>,
        conditions: Vec<Condition>,
    },
    Counterexample {
        operator: String,
        arguments: Vec<Span>,
        expected: Span,
        observed: Span,
    },
    Refuse {
        reason: Refusal,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    scene: String,
    answer: Answer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    UnknownScene,
    WrongScene,
    TooLarge,
    Malformed,
    UnknownOperator,
    WrongArity,
    OutOfBounds,
}

/// The verifier accepts this checked envelope, never an untrusted Answer.
/// Retain the exact host slice table so ordinals cannot be rebound on lookup.
pub struct Proposal<'a> {
    response: Response,
    visible: &'a [Slice<'a>],
}

impl std::fmt::Debug for Proposal<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposal")
            .field("scene", &self.response.scene)
            .field("answer", &self.response.answer)
            .finish_non_exhaustive()
    }
}

impl<'a> Proposal<'a> {
    pub fn scene(&self) -> &str {
        &self.response.scene
    }

    pub fn answer(&self) -> &Answer {
        &self.response.answer
    }

    pub fn resolve(&self, span: Span) -> Result<&'a [u8], Error> {
        span.resolve(self.visible)
    }
}

pub fn parse<'a>(
    scene: &str,
    visible: &'a [Slice<'a>],
    response: &[u8],
) -> Result<Proposal<'a>, Error> {
    let allowed = schema(scene).ok_or(Error::UnknownScene)?;
    if response.len() > MAX_RESPONSE {
        return Err(Error::TooLarge);
    }
    let response: Response = serde_json::from_slice(response).map_err(|_| Error::Malformed)?;
    if response.scene != scene {
        return Err(Error::WrongScene);
    }
    let check = |name: &str, arguments: &[Span]| {
        let operator = allowed.iter().find(|op| op.name == name).ok_or(Error::UnknownOperator)?;
        if arguments.len() != operator.parameters.len() {
            return Err(Error::WrongArity);
        }
        for argument in arguments {
            argument.resolve(visible)?;
        }
        Ok(())
    };
    match &response.answer {
        Answer::Candidate { operator, arguments, conditions } => {
            check(operator, arguments)?;
            if conditions.len() > MAX_CONDITIONS {
                return Err(Error::TooLarge);
            }
            for condition in conditions {
                condition.left.resolve(visible)?;
                condition.right.resolve(visible)?;
            }
        }
        Answer::Counterexample { operator, arguments, expected, observed } => {
            check(operator, arguments)?;
            expected.resolve(visible)?;
            observed.resolve(visible)?;
        }
        Answer::Refuse { .. } => {}
    }
    Ok(Proposal { response, visible })
}
