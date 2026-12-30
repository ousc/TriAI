//! Check a local source-witness claim against immutable slices. These are
//! observations at a specified evidence level, never a publication of R58.
//! Object membership is checked by the caller; the evaluator needs no I/O.
use super::points;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const VERSION: &str = "s14/local-witness/1";

fn validated(v: &Value) -> Option<&str> {
    let s = v["text"].as_str()?;
    (s.len() <= 65536
        && !s.is_empty()
        && v["start"].as_u64()?.checked_add(s.len() as u64) == v["end"].as_u64()
        && v["digest"] == format!("{:x}", Sha256::digest(s.as_bytes()))
        && v["object"].as_str()?.len() == 64
        && v["file"]["commit"].as_str()?.len() >= 40)
        .then_some(s)
}
fn has(t: &[&str], pattern: &[&str]) -> bool {
    !pattern.is_empty() && t.windows(pattern.len()).any(|x| x == pattern)
}
fn block<'a>(t: &'a [&'a str], open: &str, close: &str) -> Option<(&'a [&'a str], &'a [&'a str])> {
    if t.first() != Some(&open) {
        return None;
    }
    let mut n = 0;
    for (i, &v) in t.iter().enumerate() {
        if v == open {
            n += 1
        }
        if v == close {
            n -= 1;
            if n == 0 {
                return Some((&t[1..i], &t[i + 1..]));
            }
        }
    }
    None
}
fn branch<'a>(t: &'a [&'a str]) -> Option<(&'a [&'a str], &'a [&'a str])> {
    let i = t.iter().position(|&x| x == "if")?;
    let (g, r) = block(&t[i + 1..], "(", ")")?;
    Some((g, block(r, "{", "}")?.0))
}
fn diagnostic(t: &[&str], defs: &[&str]) -> bool {
    // A call constructing a diagnostic with a code from a diagnostic table.
    // This does not show a final report, committed transaction or visibility.
    t.windows(6).any(|w| {
        matches!(w[0], "." | "->") && w[2] == "(" && w[4] == "::" && has(defs, &["(", w[5], ","])
    })
}

fn check(q: &Value) -> Value {
    let level = q["claim"].as_str().unwrap_or_default();
    let verdict = |status: &str, reason: &str| {
        json!({"status":status,"reason":reason,"level":level,"version":VERSION,
        "object":q["witness"]["object"],"digest":q["witness"]["digest"],"start":q["witness"]["start"],"end":q["witness"]["end"]})
    };
    let Some(raw) = validated(&q["witness"]) else {
        return verdict("error", "invalid source interval");
    };
    let auxiliary = if q["context"].is_null() {
        ""
    } else {
        let Some(a) = validated(&q["context"]) else {
            return verdict("error", "invalid context interval");
        };
        if q["context"]["file"]["commit"] != q["witness"]["file"]["commit"]
            || q["context"]["file"]["repo"] != q["witness"]["file"]["repo"]
            || q["context"]["file"]["config"] != q["witness"]["file"]["config"]
        {
            return verdict("unresolved", "revision or configuration mismatch");
        }
        a
    };
    let code = points::tokens(raw);
    let refcode = points::tokens(auxiliary);
    let tokens = code.iter().map(|x| x.text.as_str()).collect::<Vec<_>>();
    let ctx = refcode.iter().map(|x| x.text.as_str()).collect::<Vec<_>>();
    let t = tokens.as_slice();
    let want = q["target"].as_str().unwrap_or_default();
    let evidence = |ok: bool, yes: &str, no: &str| {
        if ok {
            verdict("confirmed", yes)
        } else {
            verdict("unresolved", no)
        }
    };
    match level {
        "collection_insert" => {
            // Recover receiver from its local declaration, and the field's
            // element type from the owning declaration, not the method name.
            let owner = ctx
                .windows(2)
                .find(|w| matches!(w[0], "class" | "struct"))
                .map(|w| w[1]);
            let found = t.windows(5).any(|w| {
                if !matches!(w[1], "." | "->")
                    || w[3] != "."
                    || !matches!(w[4], "push_back" | "emplace_back" | "insert" | "append")
                {
                    return false;
                }
                let Some(class) = owner else { return false };
                if !has(t, &[class, ">", w[0]]) && !has(t, &[class, w[0]]) {
                    return false;
                }
                ctx.split(|s| *s == ";")
                    .any(|field| field.last() == Some(&w[2]) && has(field, &["<", want, ">"]))
            });
            evidence(
                found,
                "receiver and inserted collection field have the requested declared element type",
                "receiver or element type of the written collection not established",
            )
        }
        "member_mismatch_diagnostic" => {
            let ok = branch(t).is_some_and(|(g, b)| {
                let Some(i) = g.iter().position(|&s| s == "!=") else {
                    return false;
                };
                let (left, right) = g.split_at(i);
                left.windows(3)
                    .any(|x| matches!(x[1], "." | "->") && x[2] == want)
                    && right.windows(6).any(|x| {
                        matches!(x[0], "." | "->")
                            && x[1] == q["projection"].as_str().unwrap_or("")
                            && x[2] == "."
                            && x[4] == "("
                            && x[5] == ")"
                    })
                    && diagnostic(b, &ctx)
            });
            evidence(
                ok,
                "member inequality controls diagnostic construction",
                "missing inequality between the requested projections or diagnostic in its true block",
            )
        }
        "declaration" => {
            let expected = points::tokens(want);
            let sig = expected.iter().map(|x| x.text.as_str()).collect::<Vec<_>>();
            evidence(
                !sig.is_empty()
                    && sig.contains(&"(")
                    && sig.contains(&")")
                    && t.starts_with(&sig)
                    && t.get(sig.len()) == Some(&"{"),
                "qualified declaration, parameter types and function body",
                "signature or receiver mismatch",
            )
        }
        "member_equality_return" => {
            let expr = t
                .iter()
                .position(|&v| v == "return")
                .map(|i| &t[i + 1..])
                .unwrap_or_default();
            let fields: Vec<_> = expr
                .windows(5)
                .filter(|w| w[1] == "==" && matches!(w[3], "." | "->") && w[0] == w[4])
                .collect();
            evidence(
                t.first() == Some(&"bool")
                    && fields.len() >= 2
                    && fields.iter().all(|w| w[2] == fields[0][2])
                    && expr.contains(&"&&")
                    && !expr.contains(&"||"),
                "boolean return compares corresponding receiver fields in conjunction",
                "no boolean conjunction of corresponding field comparisons in return",
            )
        }
        "interval_test" => {
            // Abstract interpretation: two independently computed comparisons
            // of the same subject to different bounds feed a shared guard.
            let mut rel = vec![];
            for w in t.windows(13) {
                if w[1] == "{"
                    && w[3] == "("
                    && w[4] == "{"
                    && w[6] == ","
                    && w[8] == ","
                    && w[10] == ","
                    && w[12] == ","
                {
                    rel.push((w[0], w[2], w[5], w[7], w[9]));
                }
            }
            let ok = branch(t).is_some_and(|(g, _)| {
                rel.iter().any(|a| {
                    rel.iter().any(|b| {
                        a.0 != b.0
                            && a.1 == b.1
                            && a.2 == b.2
                            && a.3 != b.3
                            && a.4 == b.4
                            && has(g, &[a.0, "."])
                            && has(g, &[b.0, "."])
                            && g.contains(&"||")
                    })
                })
            });
            evidence(
                ok,
                "two bound operations on one input feed the same failure guard",
                "missing shared input and separate lower and upper bound dependencies",
            )
        }
        "type_definition" => {
            let named = t.windows(2).position(|w| {
                matches!(w[0], "class" | "struct" | "enum" | "interface") && w[1] == want
            });
            let ok = named.is_some_and(|i| {
                t[i + 2..]
                    .iter()
                    .position(|s| matches!(*s, ";" | "{"))
                    .is_some_and(|j| block(&t[i + 2 + j..], "{", "}").is_some())
            });
            evidence(
                ok,
                "named type with definition body",
                "no definition body for this type; a use is insufficient",
            )
        }
        "diagnostic_construction" => evidence(
            diagnostic(t, &ctx),
            "diagnostic call with a declared code; final emission not established",
            "no diagnostic construction backed by the declaration table",
        ),
        "comment" => evidence(
            t.is_empty() && raw.trim_start().starts_with("//"),
            "source comment only",
            "missing comment span",
        ),
        "occurrence" => evidence(
            !want.is_empty() && t.contains(&want),
            "source identifier occurrence only",
            "no identifier token at this location",
        ),
        "conditional_restriction" => evidence(
            branch(t).is_some_and(|(g, b)| !g.is_empty() && diagnostic(b, &ctx)),
            "local conditional diagnostic; normative applicability unknown",
            "no diagnostic in conditional exit",
        ),
        "execution" => verdict(
            "unresolved",
            "source cannot establish execution; need matching runtime observation and configuration",
        ),
        "link_binding" => verdict(
            "unresolved",
            "missing build target, object symbols, ABI and linker resolution",
        ),
        "normative_prohibition" => verdict(
            "unresolved",
            "implementation is not a normative prohibition; need independent applicable rule and its prohibitive modality",
        ),
        _ => verdict("error", "unsupported local claim"),
    }
}
pub fn verify(input: Value) -> Value {
    match input.as_array() {
        Some(requests) => Value::Array(requests.iter().map(check).collect()),
        None => check(&input),
    }
}
