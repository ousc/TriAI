//! Bounded constant evaluation on original ArkTS nodes. Unsupported values
//! stay unresolved; the runtime protocol dictionary is not a numeric oracle.
use super::{Frame, Resolver, Scan, Span, children};
use tree_sitter::Node;

/// Numeric, nonnegative target enums only. The host pins the first implicit
/// value and the maximum transaction value for the selected target.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    pub first: u32,
    pub maximum: u32,
}

#[derive(Debug, Clone)]
pub struct Code {
    pub value: Option<u32>,
    pub reads: Vec<Span>,
    /// True only when the predecessor walk reached the implicit enum base.
    pub uses_base: bool,
    pub references: Vec<(Span, Span)>,
}

impl Code {
    /// Changes are in old revision coordinates, including zero-width inserts.
    pub fn affected(&self, change: &Span) -> bool {
        self.reads.iter().any(|r| r.start <= change.end && change.start <= r.end)
    }
}

fn number(raw: &str) -> Option<u32> {
    let text = raw.replace('_', "");
    for (prefix, base) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return u32::from_str_radix(digits, base).ok();
        }
    }
    if text.len() > 1 && text.starts_with('0') { return None; }
    text.parse().ok()
}

fn combine(op: &str, a: u32, b: u32) -> Option<u32> {
    match op {
        "+" => a.checked_add(b),
        "-" => a.checked_sub(b),
        "*" => a.checked_mul(b),
        "/" if b != 0 && a % b == 0 => Some(a / b),
        "%" => a.checked_rem(b),
        // ArkTS numeric bit operations use signed 32-bit results except >>>.
        // A negative result cannot be issued as a nonnegative transaction.
        ">>>" => Some(a >> (b & 31)),
        ">>" => u32::try_from((a as i32) >> (b & 31)).ok(),
        "<<" => u32::try_from((a << (b & 31)) as i32).ok(),
        "|" => u32::try_from((a | b) as i32).ok(),
        "&" => u32::try_from((a & b) as i32).ok(),
        "^" => u32::try_from((a ^ b) as i32).ok(),
        _ => None,
    }
}

struct Eval<'a, 'b, H> {
    scan: &'b Scan<'a, H>,
    frame: &'b Frame<'a>,
    reads: Vec<Span>,
    remaining: usize,
    uses_base: bool,
    references: Vec<(Span, Span)>,
}

impl<'a, H: Resolver> Eval<'a, '_, H> {
    fn member(&mut self, name: Node<'a>, depth: usize) -> Option<u32> {
        let mut item = name;
        if let Some(parent) = name.parent().filter(|n| n.kind() == "enum_assignment") {
            if parent.child_by_field_name("name")? != name { return None; }
            item = parent;
        }
        let body = item.parent()?;
        if body.kind() != "enum_body" || body.has_error() { return None; }
        let mut increments = 0u32;
        // Walk back only as far as the last explicit initializer. Each
        // implicit member depends on the preceding delimiter and any new
        // members inserted there, not solely on the referenced name.
        loop {
            self.remaining = self.remaining.checked_sub(1)?;
            self.reads.push(item.byte_range());
            if item.kind() == "enum_assignment" {
                let initializer = item.child_by_field_name("value")?;
                return self.eval(initializer, depth + 1)?.checked_add(increments);
            }
            if !matches!(item.kind(), "property_identifier" | "identifier") { return None; }
            let mut prev = item.prev_named_sibling();
            while let Some(extra) = prev.filter(|p| p.is_extra()) {
                self.remaining = self.remaining.checked_sub(1)?;
                prev = extra.prev_named_sibling();
            }
            let start = prev.map_or(body.start_byte(), |p| p.end_byte());
            self.reads.push(start..item.start_byte());
            let Some(previous) = prev else {
                self.uses_base = true;
                return self.scan.rules.first.checked_add(increments);
            };
            item = previous;
            increments = increments.checked_add(1)?;
        }
    }

    fn eval(&mut self, node: Node<'a>, depth: usize) -> Option<u32> {
        if depth > 64 || node.has_error() { return None; }
        self.remaining = self.remaining.checked_sub(1)?;
        self.reads.push(node.byte_range());
        let source = self.scan.parsed.source();
        let child = |key: &str| node.child_by_field_name(key);
        match node.kind() {
            "number" => number(&source[node.byte_range()]),
            "parenthesized_expression" => self.eval(children(node).next()?, depth + 1),
            "binary_expression" => {
                let a = self.eval(child("left")?, depth + 1)?;
                let b = self.eval(child("right")?, depth + 1)?;
                combine(&source[child("operator")?.byte_range()], a, b)
            }
            "identifier" | "member_expression" => {
                let declaration = self.scan.declaration(node)?;
                self.references.push((node.byte_range(), declaration.byte_range()));
                self.reads.push(declaration.byte_range());
                if let Some(&actual) = self.frame.args.get(&declaration.start_byte()) {
                    return self.eval(actual, depth + 1);
                }
                let var = declaration.parent()?;
                if var.kind() != "variable_declarator" {
                    return self.member(declaration, depth);
                }
                let statement = var.parent()?;
                if statement.kind() != "lexical_declaration" || statement.child(0)?.kind() != "const"
                    || var.child_by_field_name("name")? != declaration || statement.has_error()
                {
                    return None;
                }
                self.reads.push(var.byte_range());
                self.eval(var.child_by_field_name("value")?, depth + 1)
            }
            _ => None,
        }
    }
}

pub(super) fn evaluate<'a, H: Resolver>(
    scan: &Scan<'a, H>, frame: &Frame<'a>, node: Node<'a>,
) -> Code {
    let mut eval = Eval { scan, frame, reads: Vec::new(), remaining: 2048,
        uses_base: false, references: Vec::new() };
    let value = eval.eval(node, 0).filter(|&v| v <= scan.rules.maximum);
    Code { value, reads: eval.reads, uses_base: eval.uses_base, references: eval.references }
}
