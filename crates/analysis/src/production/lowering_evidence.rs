//! Literal source observations only. No claim about the selected target,
//! the existence of generated code or which ABI alias survives linking.
use super::denominator::Observation;

fn record(out: &mut Vec<Observation>, kind: &str, line: usize, name: impl Into<String>) {
    out.push(Observation {
        kind: format!("lowering-{kind}"),
        line,
        name: name.into(),
    });
}

#[derive(Clone, Copy)]
struct Tok<'a> {
    s: &'a str,
    line: usize,
}

fn string(s: &str) -> Option<&str> {
    s.strip_prefix('"')?.strip_suffix('"')
}
fn symbol(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$'))
}

fn lex(mut text: &str, cmake: bool) -> Vec<Tok<'_>> {
    let mut tokens = Vec::new();
    let mut line = 1;
    while !text.is_empty() {
        let bytes = text.as_bytes();
        let (len, live) = if cmake && text.starts_with('#') {
            let tail = &text[1..];
            let eq = tail
                .strip_prefix('[')
                .map(|s| s.bytes().take_while(|b| *b == b'=').count());
            if let Some(n) = eq.filter(|n| tail.as_bytes().get(n + 1) == Some(&b'[')) {
                let end = format!("]{}]", &tail[1..1 + n]);
                (
                    text[n + 3..]
                        .find(&end)
                        .map_or(text.len(), |i| n + 3 + i + end.len()),
                    false,
                )
            } else {
                (text.find('\n').unwrap_or(text.len()), false)
            }
        } else if text.starts_with("//") {
            (text.find('\n').unwrap_or(text.len()), false)
        } else if text.starts_with("/*") {
            (text[2..].find("*/").map_or(text.len(), |n| n + 4), false)
        } else if bytes[0].is_ascii_whitespace() {
            (1, false)
        } else if matches!(bytes[0], b'"' | b'\'') {
            let mut i = 1;
            while i < bytes.len() && bytes[i] != bytes[0] {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            ((i + 1).min(bytes.len()), i < bytes.len())
        } else if text.starts_with("::") {
            (2, true)
        } else if bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_' {
            (
                bytes
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count(),
                true,
            )
        } else {
            (text.chars().next().unwrap().len_utf8(), true)
        };
        let s = &text[..len];
        if live {
            tokens.push(Tok { s, line })
        }
        line += s.bytes().filter(|b| *b == b'\n').count();
        text = &text[len..];
    }
    tokens
}

// Only absolute symbol-to-symbol .set, never a numeric expression. Keep the
// platform spelling, including Mach-O underscores.
fn asm_line(raw: &str, line: usize, out: &mut Vec<Observation>) {
    let raw = raw
        .split("//")
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("");
    let Some(body) = raw.trim().strip_prefix(".set") else {
        return;
    };
    if !body.starts_with(char::is_whitespace) {
        return;
    }
    let Some((a, b)) = body.split_once(',') else {
        return;
    };
    let (a, b) = (a.trim(), b.trim());
    if [a, b]
        .iter()
        .all(|s| symbol(s) && !s.as_bytes()[0].is_ascii_digit())
    {
        record(out, "asm-set", line, format!("{a} -> {b}"))
    }
}

fn qualified(t: &[Tok<'_>]) -> Option<(String, usize)> {
    if !symbol(t.first()?.s) {
        return None;
    }
    let mut end = 1;
    while end + 1 < t.len() && t[end].s == "::" && symbol(t[end + 1].s) {
        end += 2
    }
    Some((t[..end].iter().map(|v| v.s).collect(), end))
}

fn pair(t: &[Tok<'_>]) -> Option<String> {
    let (left, n) = qualified(t)?;
    if t.get(n)?.s != "," {
        return None;
    }
    let rhs = &t[n + 1..];
    let (right, m) = if let Some(v) = string(rhs.first()?.s) {
        if !symbol(v) {
            return None;
        }
        (v.to_owned(), 1)
    } else {
        qualified(rhs)?
    };
    if rhs.get(m)?.s != "}"
        || ![&left, &right].iter().any(|v| {
            v.split("::")
                .any(|s| matches!(s, "Intrinsic" | "IntrinsicKind"))
        })
    {
        return None;
    }
    Some(format!("{left} -> {right}"))
}

pub fn inspect(path: &str, text: &str) -> Vec<Observation> {
    let file = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = file.rsplit('.').next().unwrap_or("");
    let cmake = file == "cmakelists.txt" || ext == "cmake";
    let mut out = Vec::new();
    if matches!(ext, "s" | "asm") {
        for (i, s) in text.lines().enumerate() {
            asm_line(s, i + 1, &mut out)
        }
        return out;
    }
    if !cmake
        && !matches!(
            ext,
            "td" | "h" | "hh" | "hpp" | "hxx" | "inc" | "c" | "cc" | "cpp" | "cxx" | "m" | "mm"
        )
    {
        return out;
    }
    if !cmake
        && ext != "td"
        && !["Intrinsic", "alias", "asm", "argv", "Argv", "ArgV", "ARGV"]
            .iter()
            .any(|v| text.contains(*v))
    {
        return out;
    }
    let toks = lex(text, cmake);
    let mut decl = None;
    for (i, t) in toks.iter().enumerate() {
        let next = |n: usize| toks.get(i + n).map_or("", |v| v.s);
        if cmake {
            if t.s.eq_ignore_ascii_case("set")
                && next(1) == "("
                && next(2) == "LLVM_TARGET_DEFINITIONS"
            {
                let parts = &toks[i + 3..];
                if let Some(end) = parts.iter().take(32).position(|x| x.s == ")") {
                    let raw: String = parts[..end].iter().map(|x| x.s).collect();
                    let name = string(&raw).unwrap_or(&raw);
                    if name.ends_with(".td")
                        && !name.contains('$')
                        && parts[..end].windows(2).all(|v| {
                            !symbol(v[0].s) || !symbol(v[1].s) || v[0].s == "." || v[1].s == "."
                        })
                    {
                        record(&mut out, "tablegen-input", t.line, name)
                    }
                }
            }
            continue;
        }
        if ext == "td" {
            if t.s == "include" {
                if let Some(name) = string(next(1)).filter(|s| s.ends_with(".td")) {
                    record(&mut out, "tablegen-input", t.line, name)
                }
            } else if matches!(t.s, "def" | "defm" | "class" | "multiclass") && symbol(next(1)) {
                record(&mut out, "tablegen-declaration", t.line, next(1))
            }
            continue;
        }
        match t.s {
            "{" => {
                decl = None;
                if let Some(name) = pair(&toks[i + 1..]) {
                    record(&mut out, "intrinsic-map", t.line, name)
                }
            }
            ";" | "}" => decl = None,
            "asm" | "__asm__" | "__asm" if next(1) == "(" => {
                let mut asm = String::new();
                let mut j = 2;
                while let Some(part) = string(next(j)) {
                    asm.push_str(part);
                    j += 1
                }
                if next(j) == ")" {
                    for s in asm
                        .replace("\\n", "\n")
                        .replace("\\t", "\t")
                        .split(['\n', ';'])
                    {
                        asm_line(s, toks[i + 2].line, &mut out);
                    }
                }
            }
            "__attribute__" | "__attribute"
                if next(1) == "("
                    && next(2) == "("
                    && matches!(next(3), "alias" | "__alias__")
                    && next(4) == "("
                    && next(6) == ")"
                    && next(7) == ")"
                    && next(8) == ")" =>
            {
                if let (Some(a), Some(b)) = (decl, string(next(5)).filter(|s| symbol(s))) {
                    record(&mut out, "c-alias", t.line, format!("{a} -> {b}"))
                }
            }
            v if v.eq_ignore_ascii_case("argv")
                && next(1) == "["
                && next(2) == "0"
                && next(3) == "]" =>
            {
                record(&mut out, "argv0", t.line, format!("{v}[0]"))
            }
            v if next(1) == "("
                && decl.is_none()
                && symbol(v)
                && !matches!(
                    v,
                    "__declspec" | "__attribute__" | "__attribute" | "alignas"
                ) =>
            {
                decl = Some(v)
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditional_abi_spellings_remain_distinct() {
        let c = inspect(
            "CommonAlias.h",
            r#"extern "C" MRT_EXPORT bool CJ_MCC_AtomicCompareAndSwapReference(
            MemoryOrder failOrder)
            __attribute__((alias("MCC_AtomicCompareSwapReference")));"#,
        );
        assert_eq!(
            c[0].name,
            "CJ_MCC_AtomicCompareAndSwapReference -> MCC_AtomicCompareSwapReference"
        );
        assert_eq!(c[0].line, 3);
        let mac = inspect(
            "MacAlias.h",
            r#"__asm__(
            ".global _CJ_MCC_AtomicCompareAndSwapReference\n\t.set _CJ_MCC_AtomicCompareAndSwapReference,"
            "_MCC_AtomicCompareSwapReference");"#,
        );
        assert_eq!(
            mac[0].name,
            "_CJ_MCC_AtomicCompareAndSwapReference -> _MCC_AtomicCompareSwapReference"
        );
        assert_eq!(mac[0].line, 2);
    }
    #[test]
    fn source_map_and_inputs() {
        let rows = inspect(
            "CJBarrierLowering.cpp",
            r#"// {Intrinsic::fake, "fake"}
            {Intrinsic::cj_atomic_compare_swap, "CJ_MCC_AtomicCompareAndSwapReference"},
            {CHIR::IntrinsicKind::ATOMIC_COMPARE_AND_SWAP, llvm::Intrinsic::cj_atomic_compare_swap},
            ToolName = argv[0];"#,
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0].name,
            "Intrinsic::cj_atomic_compare_swap -> CJ_MCC_AtomicCompareAndSwapReference"
        );
        assert_eq!(rows[2].kind, "lowering-argv0");
        assert_eq!(
            inspect(
                "CMakeLists.txt",
                "set(LLVM_TARGET_DEFINITIONS Intrinsics.td)"
            )[0]
            .name,
            "Intrinsics.td"
        );
        assert_eq!(
            inspect(
                "Intrinsics.td",
                "def int_cj_atomic_compare_swap : Intrinsic<[llvm_i1_ty],"
            )[0]
            .name,
            "int_cj_atomic_compare_swap"
        );
        assert!(inspect("x.S", ".set val, 123\n.set ptr, target+1").is_empty());
    }
}
