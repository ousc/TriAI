//! A source location witnesses a local operation, never a proof of the full rule.
//! Require a concrete syntax operation AND a type witness in the declaration,
//! a control test, a checked operand or its local definition.
use super::*;
use serde_json::{Value, json};
fn type_ref(text: &str, ty: &str) -> bool {
    if !ty.is_ascii() || ty.len() < 3 || text.contains(['"', '\'']) {
        return false;
    }
    text.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        let name = w.to_ascii_lowercase();
        name == ty
            || name
                .strip_prefix(ty)
                .is_some_and(|r| matches!(r, "ty" | "type"))
    })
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
                index
                    && (compare
                        || diag
                        || check
                        || matches!(p.outcome.as_str(), "generate" | "call" | "filter")
                        || measure)
            }
            "length" | "literal" => {
                (measure && compare)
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
                any(&["arg", "param", "ptr", "pointer", "inout"])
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
                (diag && (g.contains("bound") || g.contains("check") || g.contains("index")))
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
    let ty = d.subject.to_ascii_lowercase();
    let mut spans = vec![&p.decl, &p.guard];
    spans.extend(&p.controls);
    spans.extend(
        s.sources
            .iter()
            .filter(|r| {
                r.kind.contains("definition")
                    || r.kind.contains("assignment")
                    || r.kind.contains("type")
            })
            .map(|r| &r.span),
    );
    let expr = &p.effect.text;
    // Token classifiers and generated operation selectors carry discriminators
    // outside the signature. A variable or function name alone is insufficient.
    let token_gate = p.guard.text.contains("::")
        && p.guard.text.contains('(')
        && expr.to_ascii_lowercase().contains("diagnos");
    if token_gate || n == 1 && p.guard.text.contains("::") {
        spans.push(&p.effect)
    }
    // Recover an enum discriminator attached to a checked operand, including
    // variants whose surface form is a compound identifier.
    let compatible = |w: &&Span| {
        type_ref(&w.text, &ty)
            || (n == 1
                && w.text.contains("::")
                && w.text.split("::").skip(1).any(|v| {
                    v.split('_')
                        .next()
                        .is_some_and(|x| x.eq_ignore_ascii_case(&ty))
                }))
    };
    let proof = spans.iter().copied().find(compatible).or_else(|| {
        if n == 4 {
            spans.iter().copied().find(|w| {
                d.terms.iter().any(|t| {
                    t != &d.subject && t.len() >= 4 && type_ref(&w.text, &t.to_ascii_lowercase())
                })
            })
        } else {
            None
        }
    })?;
    // Require a typed operation or comparison, not a coincidental function token.
    let guard = &p.guard.text;
    let ok = match d.action.as_str() {
        "identity" => p.op == "==" && expr.starts_with("return ") && expr.contains("&&"),
        "length" | "literal" => {
            matches!(p.op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") && guard.contains('.')
                || guard.contains('(') && expr.to_lowercase().contains("diagnos")
        }
        "index" => {
            (guard.contains('(') || p.op == "!=") && p.outcome.starts_with("diagnostic")
                || expr.contains('(')
                    && expr.to_lowercase().contains("index")
                    && !p.controls.is_empty()
        }
        "argument" | "convert" => {
            guard.contains("&&")
                && expr.contains('=')
                && expr.contains("->")
                && s.sources
                    .iter()
                    .any(|r| r.span.text.contains("Cast") && r.span.text.contains('<'))
        }
        "return" => {
            p.outcome.starts_with("diagnostic")
                && guard.contains('(')
                && (guard.to_ascii_lowercase().contains("ret")
                    || d.terms.iter().any(|w| {
                        w != &d.subject
                            && w.len() > 3
                            && p.decl
                                .text
                                .to_ascii_lowercase()
                                .contains(&w.to_ascii_lowercase())
                    }))
        }
        "constraint" => {
            expr.starts_with("return ")
                && expr.contains("&&")
                && expr.contains('[')
                && d.terms
                    .iter()
                    .any(|w| w != &d.subject && w.len() > 3 && expr.contains(w))
        }
        _ => false,
    };
    ok.then(||json!({"kind":"source_location","subject":d.subject,"action":d.action,"witnesses":[proof,&p.guard,&p.effect],"scope":"local syntax only; applicability and rule satisfaction unproven"}))
}
