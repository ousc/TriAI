//! Opaque-pointer LLVM, single-structure fields. Never treat an array
//! subscript, byte offset or nested pointer as a named source field.
use super::{Error, Key, Links, Nat, control::Graph, json, name, scalar};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
pub(super) mod proof;

struct Address<'a> {
    base: &'a str,
    layout: &'a str,
    index: usize,
    ty: &'a str,
}

pub(super) struct Memory<'a> {
    origins: BTreeMap<u64, &'a str>,
    allocations: BTreeMap<&'a str, &'a str>,
    addresses: BTreeMap<&'a str, Address<'a>>,
    fields: BTreeMap<(&'a str, usize), u64>,
    used: BTreeSet<usize>,
    certified: BTreeSet<&'a str>,
}

fn address<'a>(text: &'a str, layouts: &BTreeMap<&str, Vec<&'a str>>) -> Option<Address<'a>> {
    let text = text.strip_prefix("getelementptr ")?;
    let text = text.strip_prefix("inbounds ").unwrap_or(text);
    let mut parts = text.split(", ");
    let layout = name(parts.next()?)?;
    let base = name(parts.next()?.strip_prefix("ptr ")?)?;
    if !matches!(parts.next()?, "i32 0" | "i64 0") { return None; }
    let index = parts.next()?.strip_prefix("i32 ")?.parse::<usize>().ok()?;
    if parts.next().is_some() { return None; }
    let ty = *layouts.get(layout)?.get(index)?;
    Some(Address { base, layout, index, ty })
}

fn access(text: &str) -> Option<(bool, &str, &str)> {
    let (write, operands) = if let Some(data) = text.strip_prefix("store ") {
        (true, data)
    } else {
        (false, text.split_once(" = ")?.1.strip_prefix("load ")?)
    };
    let mut parts = operands.split(", ");
    let first = parts.next()?;
    let ty = if write { first.split_once(' ')?.0 } else { first };
    let pointer = name(parts.next()?.strip_prefix("ptr ")?)?;
    if parts.next().is_some_and(|v| !v.starts_with("align ")) || parts.next().is_some() { return None; }
    Some((write, ty, pointer))
}

impl<'a> Memory<'a> {
    pub(super) fn parse(ir: &'a str, graph: &Graph<'a>) -> Result<Self, Error> {
        let mut layouts = BTreeMap::new();
        for line in ir.lines() {
            let Some((layout, tail)) = line.split_once(" = type { ") else { continue };
            let Some(layout) = name(layout) else { continue };
            let Some(fields) = tail.strip_suffix(" }") else { continue };
            let fields: Vec<_> = fields.split(", ").collect();
            if fields.iter().all(|ty| scalar(ty)) && layouts.insert(layout, fields).is_some() {
                return Err(Error::Inconsistent);
            }
        }
        let mut allocations = BTreeMap::new();
        let mut addresses = BTreeMap::new();
        // GEP and alloca often have no debug point. Anchor observations at
        // the consuming operation and preserve the entire pinned IR.
        for line in ir.lines().skip_while(|line| *line != graph.header).skip(1)
            .take_while(|line| line.trim() != "}")
        {
            let Some((result, text)) = line.trim().split_once(" = ") else { continue };
            let Some(result) = name(result) else { continue };
            let text = text.split_once(", !").map_or(text, |(head, _)| head);
            if let Some(allocation) = text.strip_prefix("alloca ") {
                let mut args = allocation.split(", ");
                let Some(layout) = args.next().filter(|l| layouts.contains_key(l)) else { continue };
                if args.next().is_some_and(|v| !v.starts_with("align ")) || args.next().is_some() { continue; }
                if allocations.insert(result, layout).is_some() { return Err(Error::Inconsistent); }
            } else if let Some(field) = address(text, &layouts)
                && addresses.insert(result, field).is_some()
            { return Err(Error::Inconsistent); }
        }
        Ok(Self { origins:BTreeMap::new(), allocations, addresses, fields:BTreeMap::new(),
            used:BTreeSet::new(), certified:BTreeSet::new() })
    }

    pub(super) fn bind(&mut self, graph: &Graph<'a>, names: &mut BTreeMap<&'a str,u64>,
        dict: &mut BTreeMap<Nat, Key>) -> Result<(), Error>
    {
        for (index, &root) in self.allocations.keys().enumerate() {
            let value = 1_000_000 + 2 * index as u64;
            if names.insert(root, value).is_some() { return Err(Error::Inconsistent); }
            self.origins.insert(value, root);
            dict.insert(Nat::from(value), graph.key("value", root));
            dict.insert(Nat::from(value + 1), graph.key("object", root));
        }
        Ok(())
    }

    pub(super) fn aliases(&mut self, inputs: &[u64], links: &Links,
        span: &std::ops::Range<usize>, events: &mut Vec<Value>)
    {
        for &origin in inputs {
            let Some(&root) = self.origins.get(&origin) else { continue };
            if self.certified.insert(root) {
                events.push(json!({"span":span,"event":{"Allocate":{
                    "origin":origin,"object":origin+1,"singleton":links.singletons.contains(root)
                }}}));
            }
        }
    }

    pub(super) fn emit(&mut self, index: usize, graph: &Graph<'a>, links: &Links,
        names: &BTreeMap<&str,u64>, dict: &mut BTreeMap<Nat,Key>, events: &mut Vec<Value>)
        -> Result<bool, Error>
    {
        let op = &graph.ops[index];
        let text = op.instruction.split_once(", !").map_or(op.instruction, |(s,_)|s);
        let Some((write, ty, pointer)) = access(text) else { return Ok(false) };
        let Some(addr) = self.addresses.get(pointer) else { return Ok(false) };
        if ty != addr.ty { return Err(Error::Inconsistent); }
        let Some(&value) = names.get(addr.base) else { return Ok(false) };
        let direct = self.allocations.get(addr.base).copied();
        if direct.is_some_and(|layout| layout != addr.layout) { return Err(Error::Inconsistent); }
        let next = 3_000_000 + self.fields.len() as u64;
        let field = *self.fields.entry((addr.layout, addr.index)).or_insert(next);
        let field_key = graph.key("field", &format!("{}:{}",addr.layout,addr.index));
        self.aliases(&[value], links, &op.span, events);
        dict.insert(Nat::from(field), field_key);
        let id = 256 + index as u64;
        dict.insert(Nat::from(id), graph.key("operation", &index.to_string()));
        let event = if write {
            let unconditional = links.unconditional.contains(&index);
            if unconditional {
                // No strong update through a select, parameter or other alias.
                if direct.is_none() { return Err(Error::Inconsistent); }
                self.used.insert(index);
            }
            json!({"Write":{"op":id,"value":value,"field":field,"unconditional":unconditional}})
        } else {
            json!({"Read":{"op":id,"value":value,"field":field}})
        };
        events.push(json!({"span":op.span,"event":event}));
        Ok(!write)
    }

    pub(super) fn finish(self, links: &Links) -> Result<(), Error> {
        if self.used != links.unconditional ||
            links.singletons.iter().any(|s| !self.certified.contains(s.as_str()))
        { return Err(Error::Inconsistent); }
        Ok(())
    }
}
