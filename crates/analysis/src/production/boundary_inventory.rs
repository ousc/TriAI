//! Source-side inventory only. A named output, ABI declaration or regression
//! expectation does not imply an actual build, a resolved call or a test run.
use super::denominator::Observation;
use std::collections::BTreeSet;

fn push(out: &mut Vec<Observation>, kind: &str, line: usize, name: &str) {
    if !name.trim().is_empty() {
        out.push(Observation {
            kind: kind.into(),
            line,
            name: name.trim().into(),
        });
    }
}

pub fn inventory(path: &str, text: &str) -> Vec<Observation> {
    let mut out = Vec::new();
    let basename = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = basename.rsplit('.').next().unwrap_or("");
    if basename == "cmakelists.txt" || ext == "cmake" {
        cmake(text, &mut out);
    }
    if matches!(
        ext,
        "c" | "cc"
            | "cpp"
            | "cxx"
            | "h"
            | "hpp"
            | "hxx"
            | "hh"
            | "inc"
            | "m"
            | "mm"
            | "cj"
            | "rs"
            | "java"
            | "kt"
            | "ll"
            | "s"
            | "asm"
    ) {
        symbols(text, ext, &mut out);
    }
    if !matches!(ext, "md" | "markdown" | "rst") && text.contains(':') {
        obligations(text, &mut out);
    }
    out.sort_by_key(|o| o.line);
    out
}

// Consume CMake bracket arguments/comments as a unit, including their newlines.
fn bracket(s: &str) -> Option<usize> {
    let body = s.strip_prefix('[')?;
    let eq = body.bytes().take_while(|b| *b == b'=').count();
    let rest = body[eq..].strip_prefix('[')?;
    let close = format!("]{}]", &body[..eq]);
    Some(rest.find(&close).map_or(s.len(), |i| i + close.len() * 2))
}

fn quoted(s: &str) -> usize {
    let mut escaped = false;
    for (i, b) in s.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false
        } else if b == b'\\' {
            escaped = true
        } else if b == s.as_bytes()[0] {
            return i + 1;
        }
    }
    s.len()
}

fn cmake(mut s: &str, out: &mut Vec<Observation>) {
    let mut line = 1;
    let mut depth = 0usize;
    let mut command = String::new();
    let mut args = Vec::new();
    while !s.is_empty() {
        let mut arg = None;
        let n = match s.as_bytes()[0] {
            b'#' => bracket(&s[1..]).map_or_else(|| s.find('\n').unwrap_or(s.len()), |n| n + 1),
            b'(' => {
                depth += 1;
                1
            }
            b')' => {
                if depth == 1 {
                    action(&command, &args, out);
                    args.clear();
                    command.clear();
                }
                depth = depth.saturating_sub(1);
                1
            }
            b'"' => {
                let n = quoted(s);
                if n > 1 && s.as_bytes()[n - 1] == b'"' {
                    arg = Some(&s[1..n - 1])
                }
                n
            }
            b'[' if bracket(s).is_some() => bracket(s).unwrap_or(1),
            b if b.is_ascii_whitespace() => 1,
            _ => {
                let n = s
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, '(' | ')' | '#' | '"'))
                    .unwrap_or(s.len());
                arg = Some(&s[..n]);
                n
            }
        };
        if let Some(value) = arg {
            if depth == 0 {
                command = value.to_ascii_lowercase()
            } else if depth == 1 {
                args.push((line, value))
            }
        }
        line += s[..n].bytes().filter(|b| *b == b'\n').count();
        s = &s[n..];
    }
}

fn action(command: &str, args: &[(usize, &str)], out: &mut Vec<Observation>) {
    let emit = |out: &mut Vec<Observation>, kind: &str, i: usize| {
        if let Some(&(line, name)) = args.get(i) {
            push(out, kind, line, name)
        }
    };
    match command {
        "add_library"
        | "add_executable"
        | "add_custom_target"
        | "add_llvm_library"
        | "add_llvm_tool"
        | "add_llvm_executable"
        | "add_public_tablegen_target" => emit(out, "build-target", 0),
        "tablegen" => emit(out, "generation", 1),
        "llvm_tablegen" | "mlir_tablegen" | "clang_tablegen" => emit(out, "generation", 0),
        "configure_file" => emit(out, "generation", 1),
        "file"
            if matches!(args.first().map(|a| a.1), Some("GENERATE" | "CONFIGURE"))
                && args.get(1).map(|a| a.1) == Some("OUTPUT") =>
        {
            emit(out, "generation", 2)
        }
        "add_custom_command" if args.first().map(|a| a.1) == Some("TARGET") => {
            emit(out, "generation", 1)
        }
        "add_custom_command" if args.first().map(|a| a.1) == Some("OUTPUT") => {
            for &(line, name) in &args[1..] {
                if matches!(
                    name,
                    "COMMAND"
                        | "DEPENDS"
                        | "BYPRODUCTS"
                        | "VERBATIM"
                        | "WORKING_DIRECTORY"
                        | "COMMENT"
                        | "MAIN_DEPENDENCY"
                        | "IMPLICIT_DEPENDS"
                        | "DEPFILE"
                        | "APPEND"
                        | "JOB_POOL"
                        | "USES_TERMINAL"
                        | "CODEGEN"
                        | "COMMAND_EXPAND_LISTS"
                        | "DEPENDS_EXPLICIT_ONLY"
                        | "JOB_SERVER_AWARE"
                ) {
                    break;
                }
                push(out, "generation", line, name)
            }
        }
        "add_test" => emit(
            out,
            "test-obligation",
            usize::from(args.first().map(|a| a.1) == Some("NAME")),
        ),
        _ => {}
    }
}

fn ident(t: &str) -> bool {
    t.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
}

fn symbols(mut s: &str, ext: &str, out: &mut Vec<Observation>) {
    let mut line = 1;
    let mut head: Vec<&str> = Vec::new();
    let mut scopes = vec![false];
    while !s.is_empty() {
        let (n, live) = match s.as_bytes()[0] {
            b if b.is_ascii_whitespace() => (1, false),
            b'/' if s.starts_with("//") => (s.find('\n').unwrap_or(s.len()), false),
            b'/' if s.starts_with("/*") => (s.find("*/").map_or(s.len(), |n| n + 2), false),
            b';' if ext == "ll" => (s.find('\n').unwrap_or(s.len()), false),
            b'#' if matches!(ext, "s" | "asm") => (s.find('\n').unwrap_or(s.len()), false),
            b'"' | b'\'' => (quoted(s), true),
            b if ext == "ll"
                && (b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'-')) =>
            {
                (
                    s.bytes()
                        .take_while(|b| {
                            b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'.' | b'$' | b'-')
                        })
                        .count(),
                    true,
                )
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => (
                s.bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count(),
                true,
            ),
            _ => (s.chars().next().map_or(1, char::len_utf8), true),
        };
        let t = &s[..n];
        // Retain a declaration-sized prefix even in malformed or generated input.
        if head.len() >= 512 {
            head.drain(..256);
        }
        if live {
            let in_block = scopes.last() == Some(&true);
            if t == "{" {
                scopes.push(
                    head.ends_with(&["extern", "\"C\""])
                        || head.ends_with(&["foreign"])
                        || (ext == "rs" && head.ends_with(&["extern"])),
                );
                head.clear();
            } else if t == "}" {
                scopes.pop();
                head.clear()
            } else if t == ";" {
                head.clear()
            } else if matches!(ext, "s" | "asm")
                && head
                    .last()
                    .is_some_and(|v| matches!(*v, "globl" | "global" | "extern"))
                && ident(t)
            {
                push(out, "external-symbol", line, t);
                head.clear()
            } else if t == "(" {
                if let Some((&name, prefix)) = head.split_last() {
                    let external = match ext {
                        "ll" => prefix.contains(&"declare") && prefix.ends_with(&["@"]),
                        "cj" => {
                            prefix.ends_with(&["func"])
                                && (in_block
                                    || prefix.contains(&"foreign")
                                    || prefix.windows(2).any(|p| p == ["@", "C"]))
                        }
                        "rs" => {
                            prefix.ends_with(&["fn"]) && (in_block || prefix.contains(&"extern"))
                        }
                        "java" => prefix.contains(&"native"),
                        "kt" => prefix.contains(&"external") && prefix.ends_with(&["fun"]),
                        _ => {
                            in_block
                                || prefix.contains(&"extern")
                                || prefix.contains(&"JNIEXPORT")
                                || prefix.contains(&"dllexport")
                        }
                    };
                    if external
                        && (ident(name) || (ext == "ll" && name.starts_with('"')))
                        && !matches!(
                            name,
                            "__attribute__"
                                | "__declspec"
                                | "alignas"
                                | "noexcept"
                                | "asm"
                                | "alias"
                        )
                        && !prefix.contains(&"=")
                    {
                        push(out, "external-symbol", line, name);
                        head.clear()
                    }
                }
                head.push(t)
            } else {
                head.push(t)
            }
        }
        if t.contains('\n') {
            line += t.bytes().filter(|b| *b == b'\n').count();
            if matches!(ext, "ll" | "s" | "asm") {
                head.clear()
            }
        }
        s = &s[n..];
    }
}

// lit permits directives in several comment syntaxes and supports custom
// FileCheck prefixes. Keep the entire assertion and its own physical line.
fn obligations(text: &str, out: &mut Vec<Observation>) {
    let directives: Vec<_> = text
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let raw = line.trim_start();
            let body = ["//", ";", "#", "!", "--", "/*", "*"]
                .iter()
                .find_map(|mark| raw.strip_prefix(*mark))
                .unwrap_or(raw)
                .trim();
            let (tag, payload) = body.split_once(':')?;
            if tag.is_empty()
                || !tag
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                return None;
            }
            Some((i + 1, tag, payload.trim(), body))
        })
        .collect();
    let mut prefixes = BTreeSet::from(["CHECK"]);
    for &(_, tag, payload, _) in &directives {
        if tag != "RUN" {
            continue;
        }
        let mut words = payload.split_whitespace();
        while let Some(word) = words.next() {
            let (key, value) = word
                .split_once('=')
                .map_or((word, None), |(k, v)| (k, Some(v)));
            if matches!(
                key,
                "-check-prefix" | "--check-prefix" | "-check-prefixes" | "--check-prefixes"
            ) {
                if let Some(names) = value.or_else(|| words.next()) {
                    prefixes.extend(
                        names
                            .trim_matches(['\'', '"'])
                            .split(',')
                            .filter(|v| !v.is_empty()),
                    );
                }
            }
        }
    }
    for (line, tag, _, body) in directives {
        let check = prefixes.contains(tag)
            || tag.rsplit_once('-').is_some_and(|(prefix, suffix)| {
                prefixes.contains(prefix)
                    && matches!(suffix, "NEXT" | "SAME" | "NOT" | "DAG" | "LABEL" | "EMPTY")
            })
            || tag
                .rsplit_once("-COUNT-")
                .is_some_and(|(prefix, n)| prefixes.contains(prefix) && n.parse::<usize>().is_ok());
        if check
            || matches!(
                tag,
                "RUN"
                    | "XFAIL"
                    | "REQUIRES"
                    | "UNSUPPORTED"
                    | "ALLOW_RETRIES"
                    | "DEFINE"
                    | "REDEFINE"
            )
        {
            push(out, "test-obligation", line, body)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cmake_outputs_and_multiline_targets() {
        let rows = inventory(
            "lib/CMakeLists.txt",
            r#"# add_library(fake)
#[[ add_library(hidden) ]]
ADD_LIBRARY(
  engine STATIC engine.cc)
tablegen(LLVM IntrinsicEnums.inc -gen-intrinsic-enums)
add_custom_command(OUTPUT a.cc "two words.hpp" COMMAND gen)
file(GENERATE OUTPUT out.h CONTENT "add_library(no)")
add_test(NAME smoke COMMAND check)"#,
        );
        let actual: Vec<_> = rows.iter().map(|r| (r.line, r.name.as_str())).collect();
        assert_eq!(
            actual,
            [
                (4, "engine"),
                (5, "IntrinsicEnums.inc"),
                (6, "a.cc"),
                (6, "two words.hpp"),
                (7, "out.h"),
                (8, "smoke")
            ]
        );
    }
    #[test]
    fn abi_scopes_are_not_calls() {
        let rows=inventory("bridge.cpp","// extern void fake();\nextern \"C\" {\nvoid first();\nvoid second() { first(); }\n}\nvoid internal();");
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(
            inventory("api.cj", "foreign {\n func puts(x: CString): Int32\n}")[0].line,
            2
        );
        assert_eq!(
            inventory("api.rs", "unsafe extern \"C\" { fn puts(x: i32); }")[0].name,
            "puts"
        );
    }
    #[test]
    fn filecheck_expectations_stay_separate_from_declarations() {
        let rows=inventory("atomic.ll","; RUN: llc < %s | FileCheck %s --check-prefixes=CHECK,X86\n; XFAIL: *\n; CHECK: callq foo\n; X86-COUNT-2: ret\n; ARM-NOT: bar\ndeclare void @foo()\n");
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[1].name, "XFAIL: *");
        assert_eq!(rows[3].line, 4);
        assert_eq!(rows[4].name, "foo");
        assert_eq!(rows[4].kind, "external-symbol");
        assert_eq!(
            inventory("ir.ll", "declare i1 @llvm.cj.atomic.compare.swap()")[0].name,
            "llvm.cj.atomic.compare.swap"
        );
    }
}
