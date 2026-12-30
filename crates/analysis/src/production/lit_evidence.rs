//! Static lit obligations. A RUN is never executed and XFAIL is a condition,
//! not an observation of failure. Even a result log needs an independent
//! run receipt before it can establish the behavior of a particular build.
use super::denominator::Observation;
use std::collections::BTreeSet;

fn emit(out: &mut Vec<Observation>, line: usize, kind: &str, name: &str) {
    out.push(Observation {
        line,
        kind: kind.into(),
        name: name.into(),
    });
}

fn directive(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    let body = ["//", ";", "#", "!", "--", "/*", "*"]
        .iter()
        .find_map(|prefix| s.strip_prefix(prefix))
        .unwrap_or(s)
        .trim();
    let (key, value) = body.split_once(':')?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    Some((key, value.trim_end_matches("*/").trim()))
}

fn check_kind<'a>(tag: &'a str, prefix: &str) -> Option<&'static str> {
    match tag.strip_prefix(prefix)? {
        "-NOT" => Some("lit-check-not"),
        "" | "-NEXT" | "-SAME" | "-LABEL" | "-EMPTY" | "-DAG" => Some("lit-check"),
        suffix if suffix.strip_prefix("-COUNT-")?.parse::<usize>().ok()? > 0 => Some("lit-check"),
        _ => None,
    }
}

// Only a literal invocation checking this source can own its directives.
// A shell expression or external check file is kept as an unresolved RUN.
fn command(run: &str) -> Option<(BTreeSet<&str>, BTreeSet<&str>)> {
    if run.contains(['\'', '"', ';', '&', '$', '`', '\\', '#']) || run.contains("||") {
        return None;
    }
    let mut targets = BTreeSet::new();
    let mut prefixes = BTreeSet::new();
    let mut local = false;
    let mut found = false;
    for segment in run.split('|') {
        let mut words = segment.split_whitespace();
        let program = words.next()?;
        let checker = matches!(program, "FileCheck" | "%FileCheck");
        if found || program.starts_with("%if") {
            return None;
        }
        found = checker;
        while let Some(word) = words.next() {
            let (key, inline) = word
                .split_once('=')
                .map_or((word, None), |(k, v)| (k, Some(v)));
            match key {
                "-mtriple" | "--mtriple" | "-triple" | "--triple" | "-target" | "--target"
                | "-march" | "--march"
                    if !checker =>
                {
                    let target = inline.or_else(|| words.next())?;
                    if target.is_empty() || target.starts_with('-') {
                        return None;
                    }
                    targets.insert(target);
                }
                "-check-prefix" | "--check-prefix" | "-check-prefixes" | "--check-prefixes"
                    if checker =>
                {
                    let value = inline.or_else(|| words.next())?;
                    for prefix in value.split(',') {
                        if prefix.is_empty()
                            || prefix.starts_with('-')
                            || !prefix
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                        {
                            return None;
                        }
                        prefixes.insert(prefix);
                    }
                }
                "%s" if checker && inline.is_none() => local = true,
                _ if checker && (!word.starts_with('-') || word.contains("check-prefix")) => {
                    return None;
                }
                _ => {}
            }
        }
    }
    if !found || !local {
        return None;
    }
    if prefixes.is_empty() {
        prefixes.insert("CHECK");
    }
    Some((targets, prefixes))
}

pub fn inspect(path: &str, text: &str) -> Vec<Observation> {
    let mut out = Vec::new();
    if path.ends_with(".lit.log") || path.ends_with("/lit.log") || path == "lit.log" {
        for (i, s) in text.lines().enumerate() {
            let Some((status, test)) = s.split_once(": ") else {
                continue;
            };
            if matches!(
                status,
                "XPASS" | "XFAIL" | "PASS" | "FAIL" | "UNSUPPORTED" | "UNRESOLVED" | "TIMEOUT"
            ) && test
                .split_once(" :: ")
                .is_some_and(|(suite, case)| !suite.trim().is_empty() && !case.trim().is_empty())
            {
                emit(&mut out, i + 1, "lit-reported-result", s);
            }
        }
        return out;
    }
    if !text.contains("RUN:") || text.contains('\0') {
        return out;
    }
    let mut runs = Vec::new();
    let mut checks = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (i, s) in text.lines().enumerate() {
        let Some((tag, value)) = directive(s) else {
            continue;
        };
        let line = i + 1;
        match tag {
            "RUN" => {
                let (first, mut body) = pending.take().unwrap_or_default();
                let first = if first == 0 { line } else { first };
                if let Some(part) = value.strip_suffix('\\') {
                    body.push_str(part);
                    pending = Some((first, body));
                } else {
                    body.push_str(value);
                    runs.push((first, body));
                }
            }
            "XFAIL" => emit(&mut out, line, "lit-xfail-condition", value),
            "REQUIRES" | "UNSUPPORTED" => emit(
                &mut out,
                line,
                "lit-run-condition",
                &format!("{tag}: {value}"),
            ),
            "XPASS" => {} // Not a source-level outcome.
            _ => checks.push((line, tag, value)),
        }
    }
    if let Some((line, body)) = pending {
        emit(&mut out, line, "lit-unresolved-run", &body);
    }
    for (line, body) in runs {
        emit(&mut out, line, "lit-run", &body);
        let Some((targets, prefixes)) = command(&body) else {
            if body.contains("FileCheck") {
                emit(&mut out, line, "lit-unresolved-run", &body);
            }
            continue;
        };
        for target in targets {
            emit(&mut out, line, "lit-target", target);
        }
        for prefix in &prefixes {
            emit(&mut out, line, "lit-prefix", prefix);
        }
        for &(at, tag, value) in &checks {
            // A literal full prefix takes precedence over a directive suffix.
            let Some(kind) = prefixes.iter().rev().find_map(|p| check_kind(tag, p)) else {
                continue;
            };
            emit(&mut out, at, kind, &format!("RUN@{line} {tag}: {value}"));
        }
    }
    out.sort_by_key(|o| o.line);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinct_runs_and_outcomes() {
        let rows = inspect(
            "sample.ll",
            "; RUN: llc -mtriple=x | FileCheck %s --check-prefixes=X,Y\n; RUN: FileCheck %s --check-prefix=Z\n; XFAIL: feature\n; CHECK: ignored\n; X-NOT: call\n; Y-LABEL: entry\n; Z: exit\n; XPASS: fake :: case\n",
        );
        assert!(
            rows.iter()
                .any(|s| s.kind == "lit-check-not" && s.name == "RUN@1 X-NOT: call")
        );
        assert!(rows.iter().any(|s| s.name == "RUN@2 Z: exit"));
        assert!(
            rows.iter()
                .any(|s| s.kind == "lit-xfail-condition" && s.name == "feature")
        );
        assert_eq!(rows.iter().filter(|s| s.kind == "lit-check").count(), 2);
        assert!(!rows.iter().any(|s| s.kind == "lit-reported-result"));
        assert_eq!(
            inspect("run.lit.log", "XPASS: suite :: case (1 of 1)")[0].kind,
            "lit-reported-result"
        );
    }
}
