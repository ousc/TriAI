use crate::{compiler::Archive, contract::Report, projection::Error};
use super::control::{self, Binding};
use crate::{
    compiler::{bridge::Accepted, delivery::{self, Kind, Pinned, Sidecar}},
    publish::{Capture, Key},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Nat, identity_key};
mod memory;
pub mod joint;
pub mod sema;

/// The frontend supplies the exact call node used by R18. For a nested
/// call, slot is also the value key in the outer call's expanded arguments.
#[derive(Clone, serde::Serialize)]
pub struct Returned {
    pub site: Key,
    pub slot: Key,
    pub linkage: String,
    pub span: std::ops::Range<usize>,
}

/// Extra observations from the compiler. Strong-update claims are checked
/// against a fresh whole-body derivation before the host authorizes delivery.
/// Unconditional indices refer to control::graph ops.
#[derive(Clone, Default, serde::Serialize)]
pub struct Links {
    pub returns: BTreeMap<String, Returned>,
    pub singletons: BTreeSet<String>,
    pub unconditional: BTreeSet<usize>,
}

fn callee(text: &str) -> Option<&str> {
    let code = text.strip_prefix("call ").or_else(|| text.strip_prefix("invoke "))?;
    let (ty, signature) = code.split_once(" @")?;
    if !scalar(ty.split_ascii_whitespace().next_back()?) { return None; }
    let (linkage, _) = signature.split_once('(')?;
    let linkage = if linkage.starts_with('"') {
        linkage.strip_prefix('"')?.strip_suffix('"')?
    } else { linkage };
    (!linkage.is_empty() && !linkage.contains(['"', '\\', ' '])
        && !linkage.starts_with("llvm.")).then_some(linkage)
}
pub fn project(archive: &Archive, source: &str, sidecar: &[u8]) -> Result<Report, Error> {
    crate::flow::project(crate::contract::Language::Cangjie, archive, source, sidecar)
}

/// Host-approved correspondence to the compiler ABI, including hidden
/// arguments. None means the slot has no source-level formal. An ABI
/// position never by itself becomes a public source argument position.
#[derive(serde::Serialize)]
pub struct Function {
    pub binding: Binding,
    pub method: Key,
    pub formals: Vec<Option<Key>>,
}

fn name(value: &str) -> Option<&str> {
    let raw = value.strip_prefix('%')?;
    (!raw.is_empty() && raw.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.$-".contains(&c)))
        .then_some(value)
}

fn scalar(ty: &str) -> bool {
    matches!(ty, "i1" | "i8" | "i16" | "i32" | "i64" | "i128" | "ptr" | "float" | "double")
}

fn parameters<'a>(header: &'a str, linkage: &str) -> Result<Vec<&'a str>, Error> {
    let (_, suffix) = header.split_once('@').ok_or(Error::InvalidBytes)?;
    let rest = suffix.strip_prefix(&format!("\"{linkage}\"("))
        .or_else(|| suffix.strip_prefix(&format!("{linkage}("))).ok_or(Error::InvalidBytes)?;
    let (args, _) = rest.split_once(')').ok_or(Error::InvalidBytes)?;
    if args.is_empty() { return Ok(Vec::new()); }
    // Exclude varargs, aggregates, byval and function-pointer ABIs.
    args.split(',').map(|arg| {
        let mut fields = arg.split_ascii_whitespace();
        if !fields.next().is_some_and(scalar) || arg.contains(['(', ')']) {
            return Err(Error::Inconsistent);
        }
        fields.next_back().and_then(name).ok_or(Error::Inconsistent)
    }).collect()
}

fn value_ref(operand: &str, names: &BTreeMap<&str, u64>) -> Option<u64> {
    let id = name(operand.split_ascii_whitespace().next_back()?)?;
    names.get(id).copied()
}

/// Restrict pure operations to direct scalar SSA forms. Unknown operands do
/// not create placeholder nodes or evidence that the operation has no inputs.
fn operation(text: &str, names: &BTreeMap<&str, u64>) -> Option<(u64, Vec<u64>)> {
    let (code, args) = text.split_once(' ')?;
    let mut args = args.split(", ");
    let first = args.next()?;
    let second = args.next()?;
    let mut inputs = vec![value_ref(first, names)?, value_ref(second, names)?];
    let role = match code {
        "add" | "sub" | "mul" | "icmp" => {
            if !first.split_ascii_whitespace().any(scalar) { return None; }
            1911
        }
        "select" => {
            let third = args.next()?;
            if !first.starts_with("i1 ") || !second.split_ascii_whitespace().next().is_some_and(scalar)
                || second.split_once(' ')?.0 != third.split_once(' ')?.0 { return None; }
            inputs.push(value_ref(third, names)?);
            1912
        }
        _ => return None,
    };
    if args.next().is_some() { return None; }
    Some((role, inputs))
}

struct Lowered<'a> {
    raw: Vec<u8>,
    dictionary: BTreeMap<Nat, Key>,
    links: Links,
    proof: Option<memory::proof::Proof<'a>>,
}

fn lower<'a>(archive: &Archive, source: &str, ir: &'a [u8], function: &Function, requested: &Links)
    -> Result<Lowered<'a>, Error>
{
    let bind = &function.binding;
    let graph = control::graph(archive, source, ir, bind)?;
    let text = std::str::from_utf8(ir).map_err(|_| Error::InvalidBytes)?;
    let mut memory = memory::Memory::parse(text, &graph)?;
    let mut verified = Links { returns:requested.returns.clone(), ..Links::default() };
    let proof = if archive.gaps.is_empty() { memory.prove(text, &graph) } else { None };
    if let Some(witness) = &proof { witness.attach(&mut verified); }
    if !requested.singletons.is_subset(&verified.singletons)
        || !requested.unconditional.is_subset(&verified.unconditional)
    { return Err(Error::Inconsistent); }
    let links = &verified;
    let args = parameters(graph.header, &bind.linkage)?;
    if args.len() != function.formals.len() || args.len() > 4096 { return Err(Error::Inconsistent); }
    let mut events = Vec::<Value>::new();
    let mut dict = BTreeMap::from([(Nat::from(1), function.method.clone())]);
    let mut names = BTreeMap::new();
    let mut unique = BTreeSet::new();
    for (index, (arg, key)) in args.into_iter().zip(&function.formals).enumerate() {
        if !unique.insert(arg) { return Err(Error::Inconsistent); }
        let Some(key) = key else { continue };
        let id = index as u64 + 500_000;
        dict.insert(Nat::from(id), key.clone());
        names.insert(arg, id);
        events.push(json!({"span": bind.declaration, "event":{"Input":{"method":1, "value":id}}}));
    }
    memory.bind(&graph, &mut names, &mut dict)?;
    unique.extend(names.keys().copied());
    let mut calls = 0;
    for (index, op) in graph.ops.iter().enumerate() {
        let instruction = op.instruction.split_once(", !").map_or(op.instruction, |(head, _)| head);
        if let Some(value) = instruction.strip_prefix("ret ") {
            let Some((ty, _)) = value.split_once(' ') else { continue };
            if scalar(ty) && let Some(id) = value_ref(value, &names) {
                events.push(json!({"span":op.span, "event":{"Output":{"method":1,"value":id}}}));
            }
            continue;
        }
        let load = memory.emit(index, &graph, links, &names, &mut dict, &mut events)?;
        let Some((result, text)) = instruction.split_once(" = ") else { continue };
        let Some(result) = name(result) else { continue };
        if !unique.insert(result) { return Err(Error::Inconsistent); }
        let id = index as u64 + 256;
        if load {
            names.insert(result, id);
            continue;
        }
        if let Some(returned) = links.returns.get(result) {
            if callee(text) != Some(returned.linkage.as_str())
                || returned.span.start > op.span.start || returned.span.end < op.span.end
                || source.get(returned.span.clone()).is_none()
            { return Err(Error::Inconsistent); }
            let site = 600_000 + index as u64;
            // A compiler may identify the whole inner call as the argument
            // of the outer one. Reuse its local ID as well as its public key.
            let slot = if returned.site == returned.slot { site } else { 800_000 + index as u64 };
            dict.insert(Nat::from(site), returned.site.clone());
            dict.insert(Nat::from(slot), returned.slot.clone());
            names.insert(result, slot);
            events.push(json!({"span":returned.span,"event":{"Return":{"site":site,"slot":slot}}}));
            calls += 1;
            continue;
        }
        let Some((role, inputs)) = operation(text, &names) else { continue };
        let key = graph.key("operation", &index.to_string());
        dict.insert(Nat::from(id), key);
        names.insert(result, id);
        if role == 1912 && text.split(", ").nth(1).is_some_and(|s| s.starts_with("ptr ")) {
            // Both outcomes are possible aliases. No singleton, uniqueness,
            // strong overwrite or absence of alternatives is inferred.
            memory.aliases(&inputs[1..], links, &op.span, &mut events);
            for value in inputs[1..].iter().copied().collect::<BTreeSet<_>>() {
                events.push(json!({"span":op.span, "event":{"Copy":{
                    "op":id, "source":value, "receiver":id
                }}}));
            }
        }
        events.push(json!({"span":op.span, "event":{"Expression":{
            "op":id, "role":role, "pure":true, "inputs":inputs
        }}}));
    }
    memory.finish(links)?;
    if calls != links.returns.len() || events.is_empty()
        || dict.values().collect::<BTreeSet<_>>().len() != dict.len() {
        return Err(Error::Inconsistent);
    }
    let bytes = serde_json::to_vec(&json!({"invocation":bind.invocation, "report":bind.report,
        "events":events})).map_err(|_| Error::InvalidBytes)?;
    Ok(Lowered { raw:bytes, dictionary:dict, links:verified, proof })
}

/// Partial procedure flow only. The shared projector suppresses pure-role
/// evidence when the source compilation has unresolved diagnostics.
pub fn deliver_llvm(
    pinned: &Pinned<'_>, accepted: &Accepted, source: &str, ir: &[u8], function: &Function,
    authorize: impl FnOnce(&Archive, &Function, &[u8], &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    deliver_linked(pinned, accepted, source, ir, function, &Links::default(),
        |archive, function, ir, _, side| authorize(archive, function, ir, side))
}

pub fn deliver_linked(
    pinned: &Pinned<'_>, accepted: &Accepted, source: &str, ir: &[u8], function: &Function,
    links: &Links,
    authorize: impl FnOnce(&Archive, &Function, &[u8], &Links, &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    let archive = accepted.archive();
    let Lowered { raw, dictionary, links, proof } =
        lower(archive, source, ir, function, links).map_err(delivery::Error::Projection)?;
    let sidecar = Sidecar { kind: Kind::Flow, raw: &raw, dictionary: &dictionary };
    let mut delivered = pinned.project(accepted, sidecar, |a, side| authorize(a, function, ir, &links, side))?;
    let binding = serde_json::to_vec(&("cangjie-flow/3", function, links, proof,
        <[u8; 32]>::from(Sha256::digest(&raw)))).map_err(|_| delivery::Error::Stale)?;
    for (name, bytes) in [("llvm-ir", ir.to_vec()), ("llvm-flow", binding)] {
        let hash = format!("{:x}", Sha256::digest(&bytes));
        delivered.captures.push(Capture {
            object: ("compiler".into(), identity_key(&[name, &archive.invocation.workspace_fingerprint,
                &archive.invocation.source_key, &hash])),
            bytes, producer: archive.invocation.producer.clone(),
            version: archive.invocation.version.clone(), facts: Vec::new(),
        });
    }
    Ok(delivered)
}
