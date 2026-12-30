//! A source location witnesses a local operation, never a proof of the full rule.
//! Require a concrete syntax operation AND a type witness in the declaration,
//! a control test, a checked operand or its local definition.
use super::*;
use serde_json::{Value, json};
// Preserve identifier boundaries. A spelling in a string, comment, or
// unrelated callable cannot stand in for the tested type.
fn type_ref(text: &str, ty: &str) -> bool {
    if !ty.is_ascii()
        || ty.len() < 3
        || text.contains(['"', '\''])
        || text.contains("//")
        || text.contains("/*")
    {
        return false;
    }
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| {
            let name = w.to_ascii_lowercase();
            name == ty
                || name
                    .strip_prefix(ty)
                    .is_some_and(|rest| matches!(rest, "ty" | "type"))
        })
}
fn discriminator(text: &str, ty: &str) -> bool {
    !text.contains(['"', '\''])
        && !text.contains("//")
        && !text.contains("/*")
        && text.split("::").skip(1).any(|field| {
            let name = field
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            name.split_once('_').is_some_and(|(tag, op)| {
                tag.eq_ignore_ascii_case(ty)
                    && !op.is_empty()
                    && name.chars().all(|c| !c.is_ascii_lowercase())
            })
        })
}
fn span_ok(s: &Span) -> bool {
    s.line > 0 && !s.text.trim().is_empty() && s.start.checked_add(s.text.len()) == Some(s.end)
}
pub fn facets(p: &Point) -> [i8; 7] {
    let g = p.guard.text.to_ascii_lowercase();
    let e = p.effect.text.to_ascii_lowercase();
    let both = format!(
        "{} {} {}",
        g,
        e,
        p.controls
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase()
    );
    let any = |x: &[&str]| x.iter().any(|w| both.contains(w));
    let compare = matches!(p.op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=");
    let diag = p.outcome.starts_with("diagnostic") || e.contains("diagnos");
    let check = any(&["check", "chk", "bound", "range", "throw", "exception"]);
    let index = any(&["index", "idx", "subscript", "bound"])
        || p.terms
            .iter()
            .any(|t| t.starts_with("idx") || t.starts_with("index"));
    let measure = any(&["size", "len", "count", "numelements"]);
    let projected =
        p.op == "projection" && p.outcome == "call" && g.contains('(') && e.contains('(');
    let generated = p.outcome == "generate" && compare && e.contains('(') && !p.controls.is_empty();
    let guarded_failure =
        g.contains('(') && (e == "return false" || e.ends_with("= false") || e == "continue");
    let typed_guard = g.contains('<') && g.contains('>') && g.contains('(');
    [
        "length",
        "index",
        "identity",
        "return",
        "argument",
        "constraint",
        "literal",
    ]
    .map(|action| {
        let test = match action {
            "index" => {
                projected
                    || generated
                    || index
                        && (guarded_failure
                            || compare
                            || diag
                            || check
                            || matches!(p.outcome.as_str(), "generate" | "call" | "filter")
                            || measure)
            }
            "length" | "literal" => {
                (guarded_failure && check)
                    || (measure && compare)
                    || (any(&["integer", "number", "num", "literal", "const"]) && (diag || check))
            }
            "identity" => compare && e.starts_with("return ") && both.contains("=="),
            "constraint" => {
                e.starts_with("return ")
                    && any(&["is", "has", "satisf", "met"])
                    && both.contains('(')
            }
            "return" => diag || e.starts_with("return ") && g.contains('('),
            "argument" | "parameter" | "convert" => {
                (diag && typed_guard)
                    || any(&["arg", "param", "ptr", "pointer", "inout"])
                        && (e.contains('=') || e.contains("set") || diag)
            }
            _ => false,
        };
        if !test {
            return 0;
        }
        // Boost relation-specific operations ahead of unrelated branches in the same owner.
        let signal = match action {
            "index" => {
                generated
                    || projected
                    || (diag && (g.contains("bound") || g.contains("check") || g.contains("index")))
                    || e.contains("index") && (e.contains("check") || p.outcome == "call")
            }
            "return" => diag && (g.contains('<') && g.contains('>') || g.contains("ret")),
            "length" | "literal" => {
                diag && (g.contains("literal") || g.contains("range") || g.contains("size"))
            }
            "constraint" => e.contains('[') && e.contains("&&"),
            "argument" => {
                (g.contains("&&") && e.contains("->")) || e.contains('?') && p.outcome == "type"
            }
            _ => false,
        };
        1 + 8 * i8::from(signal)
            + i8::from(diag)
            + i8::from(compare)
            + i8::from(both.contains("&&"))
            + i8::from(index && check)
            + i8::from(measure && compare)
            + 2 * i8::from(matches!(
                p.outcome.as_str(),
                "call" | "generate" | "diagnostic"
            ))
    })
}
pub fn anchor(d: &Duty, p: &Point, s: &Slice) -> Option<Value> {
    let n = match d.action.as_str() {
        "length" => 0,
        "index" => 1,
        "identity" => 2,
        "return" => 3,
        "argument" | "parameter" | "convert" => 4,
        "constraint" => 5,
        "literal" => 6,
        _ => return None,
    };
    if facets(p)[n] == 0 || p.guard.text.is_empty() || p.effect.text.is_empty() {
        return None;
    }
    if !span_ok(&p.decl) || !span_ok(&p.guard) || !span_ok(&p.effect) {
        return None;
    }
    let guard = p.guard.text.as_str();
    let expr = p.effect.text.as_str();
    let g = guard.to_ascii_lowercase();
    let e = expr.to_ascii_lowercase();
    let diagnostic = p.outcome.starts_with("diagnostic") || e.contains("diagnos");
    let typed_test = guard.contains('<') && guard.contains('>') && guard.contains('(');
    let comparison = matches!(p.op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=");
    let token_gate = guard.contains("::") && guard.contains('(') && diagnostic;
    let mut spans = vec![("predicate", &p.guard)];
    spans.extend(p.controls.iter().map(|s| ("control", s)));
    spans.extend(
        s.sources
            .iter()
            .filter(|r| {
                matches!(
                    r.kind.split(':').next(),
                    Some("definition" | "assignment" | "type")
                )
            })
            .map(|r| ("source", &r.span)),
    );
    spans.push(("signature", &p.decl));
    spans.extend(
        s.sources
            .iter()
            .filter(|r| matches!(r.kind.as_str(), "context:type" | "context:caller"))
            .map(|r| (r.kind.as_str(), &r.span)),
    );
    if token_gate {
        spans.push(("diagnostic_selector", &p.effect));
    }
    let find = |term: &str| {
        let ty = term.to_ascii_lowercase();
        if ty.len() < 3 || !ty.is_ascii() {
            return None;
        }
        spans.iter().copied().find(|&(kind, w)| {
            if !span_ok(w) {
                return false;
            }
            let t = w.text.as_str();
            if kind == "diagnostic_selector" {
                return !t.contains(['"', '\'', '/'])
                    && t.split("::").skip(1).any(|v| {
                        let tag = v
                            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or("");
                        tag.contains('_') && tag.split('_').any(|x| x.eq_ignore_ascii_case(&ty))
                    });
            }
            if discriminator(t, &ty) {
                return true;
            }
            if !type_ref(t, &ty) {
                return false;
            }
            // Bind a type slot, not a bare variable or a coincidentally named call.
            let in_type_slot = |raw: &str| {
                let mut at = 0;
                for word in raw
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .filter(|w| !w.is_empty())
                {
                    let Some(delta) = raw[at..].find(word) else {
                        return false;
                    };
                    at += delta + word.len();
                    if !type_ref(word, &ty) {
                        continue;
                    }
                    let head = raw[..at - word.len()].trim_end();
                    let tail = raw[at..].trim_start();
                    if tail.starts_with("::")
                        || (head.ends_with('<') || head.ends_with("::"))
                            && tail.starts_with(['>', ',', '*', '&'])
                        || kind == "signature"
                            && (tail.starts_with(['&', '*', '<'])
                                || tail.chars().next().is_some_and(char::is_alphabetic))
                        || kind == "source"
                            && word.chars().next().is_some_and(char::is_uppercase)
                            && (tail.is_empty() || tail.starts_with(['*', '&']))
                    {
                        return true;
                    }
                }
                false
            };
            if kind == "signature" {
                return t
                    .split_once('(')
                    .is_some_and(|(head, args)| in_type_slot(head) || in_type_slot(args));
            }
            in_type_slot(t)
        })
    };
    let typed =
        std::iter::once(&d.subject)
            .chain(d.terms.iter().filter(|w| {
                n == 4 && w.len() >= 4 && w.chars().next().is_some_and(char::is_uppercase)
            }))
            .find_map(|term| find(term).map(|proof| (term, proof)));
    // A projection is only a value-flow location. Confirm the named receiver
    // is measured and the loop variable is actually forwarded to the callee.
    let (term, (origin, proof)) = typed.or_else(|| {
        let key = d.subject.to_ascii_lowercase();
        if n != 1
            || p.op != "projection"
            || p.outcome != "call"
            || !type_ref(guard, &key)
            || !p.decl.text.to_ascii_lowercase().contains(&key)
            || !["->", "."].iter().any(|op| {
                g.split(&format!("{key}{op}")).skip(1).any(|part| {
                    let method = part.split('(').next().unwrap_or("");
                    ["count", "len", "size", "numelements"]
                        .iter()
                        .any(|m| method.contains(m))
                })
            })
        {
            return None;
        }
        let control = p.controls.iter().find(|s| {
            let Some((binding, _)) = s.text.split_once(':') else {
                return false;
            };
            binding.split_whitespace().last().is_some_and(|it| {
                expr.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|t| t == it)
            })
        })?;
        Some((&d.subject, ("receiver_projection", control)))
    })?;
    // A projection selected by a positive type predicate only belongs to
    // its matched arm. Keep the opposite arm in the point index for counterexamples.
    if typed_test
        && expr.contains('?')
        && expr.contains(guard)
        && p.outcome == "type"
        && !selected_type_arm(guard, term, p.truth)
    {
        return None;
    }
    let indexed = g.contains("index")
        || g.contains("idx")
        || g.contains("bound")
        || e.contains("index")
        || e.contains("idx")
        || e.contains("bound");
    let failure = expr == "return false" || expr.ends_with("= false");
    let operation = match d.action.as_str() {
        "identity" if p.op == "==" && e.starts_with("return ") && e.contains("&&") => {
            "compound_equality"
        }
        "length" | "literal" if comparison && (guard.contains('.') || guard.contains("->")) => {
            "measure_comparison"
        }
        "length" | "literal" if guard.contains('(') && diagnostic => "diagnostic_guard",
        "length"
            if failure
                && guard.starts_with('!')
                && guard.contains('(')
                && !p.controls.is_empty() =>
        {
            "guarded_failure"
        }
        "index"
            if p.outcome == "generate"
                && comparison
                && p.controls.len() >= 2
                && g.contains('(')
                && e.contains('(') =>
        {
            "generated_branch"
        }
        "index"
            if p.op == "projection"
                && p.outcome == "call"
                && guard.contains('(')
                && expr.contains('(')
                && !p.controls.is_empty() =>
        {
            "projected_argument"
        }
        "index"
            if (guard.contains('(') || comparison)
                && diagnostic
                && (indexed
                    || p.controls
                        .iter()
                        .any(|w| w.text.to_ascii_lowercase().contains("index"))) =>
        {
            "index_diagnostic"
        }
        "index"
            if indexed && expr.contains('(') && !p.controls.is_empty() && e.contains("index") =>
        {
            "controlled_operation"
        }
        "index"
            if indexed
                && (failure || expr == "continue")
                && (comparison || guard.contains('(')) =>
        {
            "index_exit"
        }
        "argument" | "parameter" | "convert"
            if guard.contains("&&")
                && expr.contains('=')
                && expr.contains("->")
                && s.sources
                    .iter()
                    .any(|r| r.span.text.contains("Cast") && r.span.text.contains('<')) =>
        {
            "guarded_argument_write"
        }
        "argument" | "parameter" | "convert"
            if typed_test
                && p.outcome == "type"
                && expr.contains('?')
                && expr.contains(':')
                && expr.contains(guard)
                && expr.contains('(') =>
        {
            "conditional_type_write"
        }
        "parameter" | "return"
            if diagnostic
                && typed_test
                && origin == "predicate"
                && !p.controls.is_empty()
                && (g.contains("ret")
                    || p.decl.text.to_ascii_lowercase().contains("return")
                    || e.contains("ret")) =>
        {
            if n == 4 {
                "contrast_return_site"
            } else {
                "return_type_test"
            }
        }
        "constraint"
            if e.starts_with("return ")
                && expr.contains("&&")
                && expr.contains('[')
                && d.terms
                    .iter()
                    .any(|w| w != &d.subject && w.len() > 3 && expr.contains(w)) =>
        {
            "element_predicate"
        }
        "constraint"
            if e.starts_with("return ")
                && expr.contains("&&")
                && e.contains("param")
                && e.contains("ret")
                && d.terms
                    .iter()
                    .any(|w| w != &d.subject && w.len() > 3 && expr.contains(w)) =>
        {
            "component_predicate"
        }
        _ => return None,
    };
    let mut witnesses = vec![&p.guard, &p.effect, &p.decl];
    if !witnesses.contains(&proof) {
        witnesses.push(proof)
    }
    for ctrl in p.controls.iter().filter(|w| span_ok(w)) {
        if !witnesses.contains(&ctrl) {
            witnesses.push(ctrl)
        }
    }
    Some(
        json!({"kind":"source_location","subject":d.subject,"action":d.action,
        "witnesses":witnesses,"type_term":term,"origin":origin,"operation":operation,
        "unresolved":{"point":reason_kinds(&p.unknown),"slice":reason_kinds(&s.unknown)},
        "scope":"local syntax only; applicability and rule satisfaction unproven"}),
    )
}

fn selected_type_arm(guard: &str, term: &str, truth: bool) -> bool {
    let Some((prefix, after)) = guard.split_once('<') else {
        return false;
    };
    let Some((tested, rest)) = after.split_once('>') else {
        return false;
    };
    let pred = prefix.trim().trim_start_matches('!').trim_start();
    if !matches!(
        pred.rsplit("::").next(),
        Some("Is" | "isa" | "is" | "holds_alternative" | "instanceof")
    ) || !rest.trim_start().starts_with('(')
        || guard.contains("&&")
        || guard.contains("||")
        || !type_ref(tested, &term.to_ascii_lowercase())
    {
        return false;
    }
    let bangs = prefix
        .trim_start()
        .bytes()
        .take_while(|&x| x == b'!')
        .count();
    truth == (bangs % 2 == 0)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_selected_arm_from_alternative() {
        assert!(selected_type_arm("Is<PacketType>(v)", "Packet", true));
        assert!(!selected_type_arm("Is<PacketType>(v)", "Packet", false));
        assert!(selected_type_arm("!isa<Region>(v)", "Region", false));
        assert!(!selected_type_arm("isa<Region>(v) || flag", "Region", true));
        assert!(!selected_type_arm("make<Region>(v)", "Region", true));
    }
}

// A location's identity must survive alpha-renaming and relocation. Keep the
// complete offending projections and offsets on the linked point and slice;
// the anchor describes the class of each open premise, in traversal order.
fn reason_kinds(values: &[String]) -> Vec<&str> {
    values
        .iter()
        .map(|s| s.split_once(':').map_or(s.as_str(), |(kind, _)| kind))
        .collect()
}
#[test]
fn open_reason_identity_is_alpha_invariant() {
    let a = vec![
        "origin-open:source.value".to_owned(),
        "exit-budget:92".to_owned(),
    ];
    let b = vec![
        "origin-open:replacement.value".to_owned(),
        "exit-budget:103".to_owned(),
    ];
    assert_eq!(reason_kinds(&a), reason_kinds(&b));
    assert_ne!(
        reason_kinds(&a),
        reason_kinds(&["target-binding".to_owned()])
    );
}
