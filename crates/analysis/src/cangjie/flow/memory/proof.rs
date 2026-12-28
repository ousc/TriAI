//! Sufficient proof for a frame-local object. The whole emitted body must
//! be a straight-line leaf, not just the debug-visible subset of its CFG.
//! A stack slot here denotes the object in the analyzed activation only:
//! there is no call, address escape, alias selection or recurrent edge.
use super::{Graph, Links, Memory, access, scalar};
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Serialize)]
pub(crate) struct Proof<'a> {
    header: usize,
    exit: usize,
    allocations: BTreeMap<&'a str, usize>,
    writes: Vec<Write<'a>>,
}

#[derive(serde::Serialize)]
struct Write<'a> {
    op: usize,
    root: &'a str,
    field: usize,
    address: usize,
    store: usize,
}

impl Proof<'_> {
    pub(crate) fn attach(&self, links: &mut Links) {
        for write in &self.writes {
            links.singletons.insert(write.root.to_owned());
            links.unconditional.insert(write.op);
        }
    }
}

fn non_pointer(ty: &str) -> bool {
    scalar(ty) && ty != "ptr"
}

fn debug(line: &str) -> Option<&str> {
    let (head, anchor) = line.rsplit_once(", !dbg !")?;
    if anchor.is_empty() || !anchor.bytes().all(|b| b.is_ascii_digit()) || head.contains(", !") {
        return None;
    }
    Some(head)
}

impl<'a> Memory<'a> {
    pub(crate) fn prove(&self, ir: &'a str, graph: &Graph<'a>) -> Option<Proof<'a>> {
        let mut lines = ir.lines().enumerate();
        let (header, _) = lines.find(|(_, line)| std::ptr::eq(*line, graph.header))?;
        let mut proof = Proof { header:header+1, exit:0, allocations:BTreeMap::new(), writes:Vec::new() };
        let mut pointers = BTreeMap::new();
        let mut defined = BTreeSet::new();
        let mut entered = false;
        let mut current = 0;
        for (index, raw) in lines {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') { continue; }
            if line == "}" {
                return (proof.exit != 0 && current == graph.ops.len() && !proof.writes.is_empty())
                    .then_some(proof);
            }
            if proof.exit != 0 { return None; }
            if !entered && line.split_once(':').is_some_and(|(label, tail)|
                !label.contains(' ') && (tail.is_empty() || tail.trim_start().starts_with(';')))
            {
                entered = true;
                continue;
            }
            entered = true;
            let text = if line.contains(", !") { debug(line)? } else { line };
            let (result, expr) = match text.split_once(" = ") {
                Some((result, expr)) if defined.insert(result) => (Some(result), expr),
                Some(_) => return None,
                None => (None, text),
            };
            if expr.starts_with("alloca ") {
                let root = result?;
                // Memory::parse accepts only one fixed, named struct with
                // scalar members. Reject dynamic counts and address spaces.
                let layout = self.allocations.get(root)?;
                if expr.split(", ").next()?.strip_prefix("alloca ")? != *layout { return None; }
                proof.allocations.insert(root, index + 1);
                continue;
            }
            if expr.starts_with("getelementptr ") {
                let field = self.addresses.get(result?)?;
                if !proof.allocations.contains_key(field.base)
                    || self.allocations.get(field.base).copied() != Some(field.layout)
                { return None; }
                pointers.insert(result?, index + 1);
                continue;
            }
            // Every effect must have an exact source anchor and be the same
            // instruction, in the same order, as the projected control graph.
            if !std::ptr::eq(graph.ops.get(current)?.instruction, line) { return None; }
            let op = current;
            current += 1;
            if let Some((write, ty, address)) = access(text) {
                let field = self.addresses.get(address)?;
                let address_line = *pointers.get(address)?;
                if !non_pointer(ty) || ty != field.ty || write == result.is_some() { return None; }
                if write {
                    proof.writes.push(Write { op, root:field.base, field:field.index,
                        address:address_line, store:index + 1 });
                }
                continue;
            }
            if let Some(ret) = text.strip_prefix("ret ") {
                if ret != "void" && !non_pointer(ret.split_once(' ')?.0) { return None; }
                proof.exit = index + 1;
                continue;
            }
            if result.is_none() || !matches!(expr.split_once(' ')?.0, "add" | "sub" | "mul") {
                return None;
            }
        }
        None
    }
}
