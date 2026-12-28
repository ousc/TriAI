//! Transaction-directed traversal. Only source expressions resolving to the
//! incoming immutable parameter can select a handler by transaction value.
use super::{Call, Code, Error, Exit, Frame, Node, Path, Resolver, Scan, children, code, harmless, one};
use crate::production::s10::reply::{Action, Candidate, Index, Resolved, Step};

impl<'a, H: Resolver> Scan<'a, H> {
    fn incoming(&self, frame: &Frame<'a>, node: Node<'a>) -> bool {
        let Some(expected) = self.selector.and_then(|s| s.parameter.as_ref()) else { return false };
        if let Some(decoder) = self.decoder {
            return self.original(frame, node).is_some_and(|n| n.byte_range() == *decoder);
        }
        self.original(frame, node).filter(|n| n.kind() == "identifier")
            .and_then(|n| self.declaration(n)).is_some_and(|decl| decl.byte_range() == *expected)
    }

    pub(super) fn compare(&self, frame: &Frame<'a>, test: Node<'a>) -> Option<(Code, Option<bool>)> {
        let selector = self.selector?;
        if test.kind() != "binary_expression" { return None; }
        let left = test.child_by_field_name("left")?;
        let right = test.child_by_field_name("right")?;
        let equal = match test.child_by_field_name("operator")?.kind() {
            "===" | "==" => true,
            "!==" | "!=" => false,
            _ => return None,
        };
        let other = if self.incoming(frame, left) { right }
            else if self.incoming(frame, right) { left }
            else { return None };
        let value = code::evaluate(self, frame, other);
        let passes = value.value.map(|v| (v == selector.transaction) == equal);
        Some((value, passes))
    }

    pub(super) fn subscript_call(&self, node: Node<'a>) -> Option<Call> {
        self.selector?;
        let target = node.child_by_field_name("function")?;
        if target.kind() != "subscript_expression" { return None; }
        let index = target.child_by_field_name("index")?;
        let args = node.child_by_field_name("arguments")?;
        if !harmless(index, 0) || args.kind() != "arguments" { return None; }
        Some(Call {
            full: node.byte_range(),
            reference: target.byte_range(),
            receiver: Some(target.child_by_field_name("object")?.byte_range()),
            arguments: children(args).map(|n| n.byte_range()).collect(),
            enclosing: crate::nodes::enclosing(node, &["function_declaration", "method_definition",
                "function_expression", "arrow_function"]),
        })
    }

    pub(super) fn boundary(&mut self, frame: &Frame<'a>, call: &Call, action: Action)
        -> Result<Resolved, Error>
    {
        let argument = |i: usize| call.arguments.get(i).ok_or(Error::Invalid);
        Ok(match action {
            Action::Handler => Resolved::Handler,
            Action::Encode { value } => Resolved::Encode(argument(value)?.clone()),
            Action::Decode => Resolved::Decode,
            Action::Callback => Resolved::Callback,
            Action::Reject => Resolved::Reject,
            Action::LocalDefault => Resolved::LocalDefault,
            Action::Send { code: i } => {
                let expr = self.exact(argument(i)?).ok_or(Error::Invalid)?;
                Resolved::Send(code::evaluate(self, frame, expr))
            }
            Action::Table { selector, entries } => {
                let index = match selector {
                    Index::Argument(i) => self.exact(argument(i)?),
                    Index::Subscript => self.exact(&call.reference)
                        .filter(|n| n.kind() == "subscript_expression")
                        .and_then(|n| n.child_by_field_name("index")),
                };
                if !index.is_some_and(|n| self.incoming(frame, n)) {
                    return Ok(Resolved::Unknown);
                }
                self.spend(entries.len())?;
                let mut candidates = Vec::new();
                for entry in entries {
                    let site = self.exact(&entry.site).ok_or(Error::Invalid)?;
                    let key = self.exact(&entry.key).ok_or(Error::Invalid)?;
                    let reference = self.exact(&entry.handler).ok_or(Error::Invalid)?;
                    let linked = match site.kind() {
                        "pair" => {
                            let mut field = site.child_by_field_name("key");
                            if field.is_some_and(|n| n.kind() == "computed_property_name") {
                                field = field.and_then(one);
                            }
                            field == Some(key) && site.child_by_field_name("value") == Some(reference)
                        }
                        "call_expression" => site.child_by_field_name("arguments").is_some_and(|args|
                            key.parent() == Some(args) && reference.parent() == Some(args)),
                        _ => false,
                    };
                    if !linked || key == reference { return Err(Error::Invalid); }
                    let resolved = match reference.kind() {
                        "arrow_function" | "function_expression" => Some(reference),
                        _ => self.declaration(reference),
                    };
                    candidates.push(Candidate {
                        site: entry.site, code: code::evaluate(self, frame, key),
                        reference: entry.handler, declaration: resolved.map(|n| n.byte_range()),
                    });
                }
                Resolved::Table { entries: candidates }
            }
        })
    }

    pub(super) fn switch(&mut self, frame: &Frame<'a>, node: Node<'a>, mut path: Path, depth: usize)
        -> Result<Vec<Path>, Error>
    {
        let value = node.child_by_field_name("value").ok_or(Error::Invalid)?;
        if !self.incoming(frame, value) {
            path.exit = Exit::Unresolved(node.byte_range());
            return Ok(vec![path]);
        }
        let target = self.selector.ok_or(Error::Invalid)?.transaction;
        let body = node.child_by_field_name("body").ok_or(Error::Invalid)?;
        let cases: Vec<_> = children(body).collect();
        self.spend(cases.len())?;
        let mut default = None;
        let mut selected = None;
        for (i, case) in cases.iter().enumerate() {
            if case.kind() == "switch_default" {
                if default.replace(i).is_some() { return Err(Error::Invalid); }
                continue;
            }
            if case.kind() != "switch_case" { return Err(Error::Invalid); }
            let test = case.child_by_field_name("value").ok_or(Error::Invalid)?;
            let code = code::evaluate(self, frame, test);
            let matches = code.value == Some(target);
            let unknown = code.value.is_none();
            self.spend(code.reads.len())?;
            path.dispatch.push(Step::Code { test: test.byte_range(), value: code, selected: matches });
            if unknown {
                path.exit = Exit::Unresolved(test.byte_range());
                return Ok(vec![path]);
            }
            if matches { selected = Some(i); break; }
        }
        let Some(start) = selected.or(default) else { return Ok(vec![path]) };
        let mut paths = vec![path];
        // Fall-through executes bodies without evaluating later case labels.
        for &case in &cases[start..] {
            let label = case.child_by_field_name("value");
            for statement in children(case).filter(|n| Some(*n) != label) {
                let mut next = Vec::new();
                for p in paths {
                    if matches!(p.exit, Exit::Fallthrough) {
                        next.extend(self.walk(frame, statement, p, depth + 1)?);
                    } else {
                        next.push(p);
                    }
                }
                paths = next;
                if paths.iter().all(|p| !matches!(p.exit, Exit::Fallthrough)) { break; }
            }
        }
        for path in &mut paths {
            if matches!(path.exit, Exit::Break(_)) { path.exit = Exit::Fallthrough; }
        }
        Ok(paths)
    }
}
