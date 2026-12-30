//! Check a local source-witness claim against immutable slices. These are
//! observations at a specified evidence level, never a publication of R58.
//! Object membership is checked by the caller; the evaluator needs no I/O.
use super::points;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const VERSION: &str = "s14/local-witness/2";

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

// The local claim is syntactic. Require the entire return to be a
// positive conjunction, not just two token windows somewhere inside it.
// Unsupported scopes and aliases remain unresolved.
fn member_equality(t: &[&str]) -> Option<bool> {
    fn ident(s: &str) -> bool {
        s.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
    }
    fn unparen<'a>(mut t: &'a [&'a str]) -> Option<&'a [&'a str]> {
        for _ in 0..16 {
            if t.first() != Some(&"(") {
                return Some(t);
            }
            let (inside, rest) = block(t, "(", ")")?;
            if !rest.is_empty() {
                return Some(t);
            }
            t = inside;
        }
        None
    }
    if t.first() != Some(&"bool") {
        return None;
    }
    let start = t.iter().position(|&s| s == "(")?;
    let (args, tail) = block(&t[start..], "(", ")")?;
    let names = args
        .split(|&x| x == ",")
        .map(|a| {
            let name = *a.last()?;
            (a.len() >= 2 && ident(name) && !a.contains(&"=")).then_some(name)
        })
        .collect::<Option<Vec<_>>>()?;
    let (body, rest) = block(tail.strip_prefix(&["const"]).unwrap_or(tail), "{", "}")?;
    if !rest.is_empty() {
        return None;
    }
    let ret = body.iter().position(|&x| x == "return")?;
    let projection = match &body[..ret] {
        [] => None,
        [
            "auto",
            alias,
            "=",
            "dynamic_cast",
            "<",
            "const",
            ty,
            "*",
            ">",
            "(",
            "&",
            base,
            ")",
            ";",
        ] if ident(alias) && ident(ty) && names.contains(base) => Some(*alias),
        _ => return None,
    };
    let expr = unparen(body[ret + 1..].strip_suffix(&[";"])?)?;
    let mut peer = None;
    let mut fields = std::collections::BTreeSet::new();
    for (i, term) in expr.split(|&x| x == "&&").enumerate() {
        let atom = unparen(term)?;
        if i == 0 && projection.is_some_and(|a| atom == [a]) {
            continue;
        }
        let negated = atom.first() == Some(&"!");
        let eq = unparen(atom.strip_prefix(&["!"]).unwrap_or(atom))?;
        let (left, right) = eq.split_at(eq.iter().position(|&x| x == "==")?);
        let [owner, access, field] = unparen(&right[1..])? else {
            return None;
        };
        if !matches!(*access, "." | "->") || !ident(field) || !ident(owner) {
            return None;
        }
        let name = match unparen(left)? {
            [v] if ident(v) && !names.contains(v) && Some(*v) != projection => *v,
            ["this", "->", v] if ident(v) => *v,
            [v, "." | "->", _] if names.contains(v) => return Some(false),
            _ => return None,
        };
        if name != *field || negated || peer.is_some_and(|pair| pair != (*owner, *access)) {
            return Some(false);
        }
        if !(names.contains(owner) || (projection == Some(*owner) && *access == "->")) {
            return None;
        }
        peer = Some((*owner, *access));
        fields.insert(name);
    }
    Some(fields.len() >= 2)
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
        "member_equality_return" => match member_equality(t) {
            Some(true) => verdict(
                "confirmed",
                "boolean return compares corresponding receiver fields in conjunction",
            ),
            Some(false) => verdict(
                "rejected",
                "return does not positively compare distinct corresponding fields of the receiver and one peer",
            ),
            None => verdict(
                "unresolved",
                "return expression or receiver binding not established",
            ),
        },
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

#[cfg(test)]
mod tests {
    use super::*;
    fn member(source: &str) -> Value {
        let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
        verify(json!({"claim":"member_equality_return","witness":{"text":source,"start":0,"end":source.len(),"file":{"commit":"a".repeat(40)},"digest":digest,"object":digest}}))["status"].clone()
    }
    #[test]
    fn whole_conjunction_and_single_peer() {
        let test = |e: &str| {
            member(&format!(
                "bool eq(const X& rhs, const X& alias) const {{return {e};}}"
            ))
        };
        assert_eq!(test("(this->y == rhs.y) && x == rhs.x"), "confirmed");
        for e in [
            "x == rhs.x && !(y == rhs.y)",
            "x == rhs.x && alias.y == rhs.y",
            "x == rhs.x && y == alias.y",
            "x == rhs.x && y == rhs.z",
            "x == rhs.x && x == rhs.x",
        ] {
            assert_eq!(test(e), "rejected", "{e}");
        }
        for e in [
            "!(x == rhs.x && y == rhs.y)",
            "x == rhs.x && y == rhs.y || flag",
            "x == rhs.x && y == rhs.y ? false : true",
        ] {
            assert_ne!(test(e), "confirmed", "{e}");
        }
    }
    #[test]
    fn cast_projection_requires_input_binding() {
        let code = "bool Record::operator==(const Base& other) const { auto p = dynamic_cast<const Record*>(&other); return p && a == p->a && b == p->b; }";
        assert_eq!(member(code), "confirmed");
        assert_eq!(member(&code.replace("&other", "&unbound")), "unresolved");
    }
}
