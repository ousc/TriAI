//! Replay literal LLVM mapping evidence against the full source blobs. The
//! strongest verdict covers static table entries and an alias to a function
//! definition only. Neither ABI compatibility nor build selection is inferred.
use super::{operation_path::Candidate, source_inventory::Site};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    StaticMapping,
    Candidate,
    Excluded,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct Verdict {
    pub status: Status,
    pub reason: &'static str,
    pub conditions: Vec<String>,
}

fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn same(a: &Site, b: &Site) -> bool {
    a.tree == b.tree && a.slot == b.slot
}

// Compact outside strings, but keep identifier boundaries. Count physical
// lines through block comments and hide raw string payloads.
fn source(text: &str) -> Vec<String> {
    let mut rows = Vec::new();
    let mut block = false;
    let mut raw: Option<String> = None;
    for line in text.lines() {
        let mut s = line;
        let mut row = String::new();
        let mut gap = false;
        while !s.is_empty() {
            if let Some(end) = raw.as_ref() {
                let Some(i) = s.find(end) else { break };
                s = &s[i + end.len()..];
                raw = None;
                continue;
            }
            if block {
                let Some(i) = s.find("*/") else { break };
                s = &s[i + 2..];
                block = false;
                gap = true;
                continue;
            }
            if s.starts_with("//") {
                break;
            }
            if s.starts_with("/*") {
                s = &s[2..];
                block = true;
                continue;
            }
            if let Some(tail) = s.strip_prefix("R\"") {
                if let Some((delimiter, rest)) = tail.split_once('(') {
                    if delimiter.len() <= 16 && !delimiter.contains(char::is_whitespace) {
                        raw = Some(format!("){delimiter}\""));
                        s = rest;
                        row.push('?');
                        continue;
                    }
                }
            }
            let ch = s.chars().next().unwrap();
            s = &s[ch.len_utf8()..];
            if ch.is_whitespace() {
                gap = true;
                continue;
            }
            if gap
                && (ch.is_ascii_alphanumeric() || ch == '_')
                && row.ends_with(|v: char| v.is_ascii_alphanumeric() || v == '_')
            {
                row.push(' ')
            }
            gap = false;
            row.push(ch);
            if matches!(ch, '"' | '\'') {
                let mut escaped = false;
                for v in s.chars() {
                    row.push(v);
                    s = &s[v.len_utf8()..];
                    if !escaped && v == ch {
                        break;
                    }
                    escaped = !escaped && v == '\\';
                }
            }
        }
        rows.push(row)
    }
    rows
}

fn guards(
    rows: &[String],
    site: &Site,
    out: &mut Vec<String>,
) -> Result<(), (Status, &'static str)> {
    let mut stack: Vec<String> = Vec::new();
    for row in &rows[..site.line - 1] {
        if row.starts_with("#if") {
            stack.push(row.clone());
        } else if row.starts_with("#else") || row.starts_with("#elif") {
            let Some(last) = stack.last_mut() else {
                return Err((Status::Unknown, "unbalanced_condition"));
            };
            if last == "#if 1" {
                *last = "#if 0".into()
            } else {
                last.push_str(" / ");
                last.push_str(row)
            }
        } else if row.starts_with("#endif") && stack.pop().is_none() {
            return Err((Status::Unknown, "unbalanced_condition"));
        }
    }
    for condition in stack {
        out.push(format!("{}:{} {condition}", site.path, site.line));
        if matches!(condition.as_str(), "#if 0" | "#if(0)") {
            return Err((Status::Excluded, "disabled_source"));
        }
    }
    Ok(())
}

type Check<T> = Result<T, (Status, &'static str)>;
fn load(site: &Site, text: Option<&str>, conditions: &mut Vec<String>) -> Check<Vec<String>> {
    let text = text.ok_or((Status::Unknown, "missing_source"))?;
    if format!("{:x}", Sha256::digest(text.as_bytes())) != site.blob {
        return Err((Status::Unknown, "blob_mismatch"));
    }
    let rows = source(text);
    if site.line == 0 || site.line > rows.len() {
        return Err((Status::Unknown, "line_out_of_range"));
    }
    guards(&rows, site, conditions)?;
    Ok(rows)
}

fn table(rows: &[String], site: &Site, key: &str, value: &str) -> Check<()> {
    let i = site.line - 1;
    // Require one complete initializer. Never consume the value from the
    // next entry or join across a preprocessor directive.
    let mut row = String::new();
    for part in rows[i..].iter().take(8) {
        if part.starts_with('#') || part.contains(';') || (!row.is_empty() && part.contains('{')) {
            break;
        }
        row.push_str(part);
        if part.contains('}') {
            break;
        }
    }
    if !row.contains('}') {
        return Err((Status::Candidate, "incomplete_entry"));
    }
    if row.strip_suffix(',').unwrap_or(&row) != format!("{{{key},{value}}}") {
        return Err((Status::Excluded, "entry_mismatch"));
    }
    // A pair in a comment, a loose initializer or an unrelated expression
    // is insufficient. Require an enclosing named map with a unique key.
    let start = rows[..i]
        .iter()
        .rposition(|r| r.ends_with('{') || r.ends_with(';'))
        .ok_or((Status::Candidate, "unknown_table"))?;
    let head = &rows[start];
    if !head.ends_with('{')
        || !["StdMap<", "std::map<", "std::unordered_map<", "DenseMap<"]
            .iter()
            .any(|p| head.contains(*p))
        || !head
            .split_once('>')
            .is_some_and(|(_, tail)| identifier(tail.trim_end_matches('{').trim_end_matches('=')))
    {
        return Err((Status::Candidate, "unknown_table"));
    }
    let end = rows[i..]
        .iter()
        .position(|r| r.ends_with("};"))
        .ok_or((Status::Candidate, "open_table"))?
        + i;
    let prefix = format!("{{{key},");
    if rows[start + 1..=end]
        .iter()
        .filter(|r| r.starts_with(&prefix))
        .count()
        != 1
    {
        return Err((Status::Candidate, "ambiguous_entry"));
    }
    Ok(())
}

fn function<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let body = s.strip_prefix("extern\"C\"")?;
    let (ty, rest) = body.split_once('(')?;
    let prefix = ty.strip_suffix(name)?;
    if prefix.is_empty() || !prefix.ends_with([' ', '*', '&']) {
        return None;
    }
    let (params, tail) = rest.split_once(')')?;
    (!params.contains(['(', ';', '{', '}'])).then_some(tail)
}

pub fn verify<'a>(
    candidate: &Candidate<'_>,
    mut read: impl FnMut(&Site) -> Option<&'a str>,
) -> Verdict {
    let mut conditions = Vec::new();
    let result = (|| -> Check<()> {
        let td = candidate.tablegen;
        let map = candidate.lowering;
        let alias = candidate.runtime_binding;
        if !same(td, map)
            || td.slot == alias.slot
            || td.kind != "lowering-tablegen-declaration"
            || map.kind != "lowering-intrinsic-map"
        {
            return Err((Status::Excluded, "inconsistent_mount_or_kind"));
        }
        let id = td
            .name
            .strip_prefix("int_")
            .filter(|v| identifier(v))
            .ok_or((Status::Excluded, "bad_intrinsic"))?;
        let (key, entry) = map
            .name
            .split_once(" -> ")
            .ok_or((Status::Excluded, "bad_mapping"))?;
        if !(key == format!("Intrinsic::{id}") || key == format!("llvm::Intrinsic::{id}"))
            || !identifier(entry)
        {
            return Err((Status::Excluded, "different_intrinsic"));
        }
        let defs = load(td, read(td), &mut conditions)?;
        let prefix = format!("def {}:Intrinsic<", td.name);
        if !td.path.ends_with(".td") || !defs[td.line - 1].starts_with(&prefix) {
            return Err((Status::Excluded, "not_intrinsic_definition"));
        }
        let body = defs[td.line - 1..]
            .iter()
            .take(32)
            .map(String::as_str)
            .collect::<String>();
        if !body
            .split_once(';')
            .is_some_and(|(d, _)| d.ends_with('>') && !d[prefix.len()..].contains("def "))
        {
            return Err((Status::Candidate, "incomplete_intrinsic"));
        }
        if defs.iter().filter(|r| r.starts_with(&prefix)).count() != 1 {
            return Err((Status::Candidate, "duplicate_intrinsic"));
        }
        table(
            &load(map, read(map), &mut conditions)?,
            map,
            key,
            &format!("\"{entry}\""),
        )?;
        if let Some(op) = candidate.generated_call {
            let (kind, llvm) = op
                .name
                .split_once(" -> ")
                .ok_or((Status::Excluded, "bad_origin"))?;
            if op.kind != "lowering-intrinsic-map"
                || op.slot == td.slot
                || op.slot == alias.slot
                || !kind.rsplit_once("::").is_some_and(|(k, v)| {
                    k.split("::").last() == Some("IntrinsicKind") && identifier(v)
                })
                || llvm != format!("llvm::Intrinsic::{id}")
            {
                return Err((Status::Excluded, "different_operation"));
            }
            table(&load(op, read(op), &mut conditions)?, op, kind, llvm)?;
        }
        let (public, target) = alias
            .name
            .split_once(" -> ")
            .ok_or((Status::Excluded, "bad_binding"))?;
        if public != entry || !identifier(target) || target == entry {
            return Err((Status::Excluded, "different_alias"));
        }
        let aliases = load(alias, read(alias), &mut conditions)?;
        let i = alias.line - 1;
        if alias.kind == "lowering-asm-set" {
            let raw = aliases[i..]
                .iter()
                .take(4)
                .map(String::as_str)
                .collect::<String>()
                .replace("\"\"", "");
            let set = format!(".set{entry},{target}");
            let asm = format!(".set {entry},{target}");
            if !(raw.starts_with(&asm)
                || raw.starts_with(&set)
                || raw.contains(&format!(".set {entry},{target}\"")))
            {
                return Err((Status::Excluded, "assembly_binding_mismatch"));
            }
            return Err((Status::Candidate, "assembler_symbol_decoration"));
        }
        if alias.kind != "lowering-c-alias" {
            return Err((Status::Excluded, "unsupported_alias"));
        }
        let start = aliases[..=i]
            .iter()
            .rposition(|s| s.starts_with("extern\"C\""))
            .ok_or((Status::Candidate, "unresolved_alias_scope"))?;
        let decl = aliases[start..=i].concat();
        if !function(&decl, entry)
            .is_some_and(|tail| tail == format!("__attribute__((alias(\"{target}\")));"))
        {
            return Err((Status::Excluded, "alias_declaration_mismatch"));
        }
        let dest = candidate
            .target
            .ok_or((Status::Candidate, "no_target_site"))?;
        if !same(alias, dest) || dest.kind != "external-symbol" || dest.name != target {
            return Err((Status::Excluded, "different_target"));
        }
        let rows = load(dest, read(dest), &mut conditions)?;
        let signature = rows[dest.line - 1..]
            .iter()
            .take(24)
            .map(String::as_str)
            .collect::<String>();
        let tail =
            function(&signature, target).ok_or((Status::Candidate, "unresolved_signature"))?;
        if tail.starts_with(';') {
            return Err((Status::Candidate, "declaration_only"));
        }
        if !tail.starts_with('{') {
            return Err((Status::Candidate, "unresolved_definition"));
        }
        Ok(())
    })();
    let (status, reason) = result
        .err()
        .unwrap_or((Status::StaticMapping, "literal_mapping_to_definition"));
    Verdict {
        status,
        reason,
        conditions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn site(slot: &str, file: &str, kind: &str, name: &str, line: usize, source: &str) -> Site {
        Site {
            slot: Some(slot.into()),
            tree: slot.into(),
            path: file.into(),
            blob: format!("{:x}", Sha256::digest(source.as_bytes())),
            line,
            kind: kind.into(),
            name: name.into(),
            occurrence: 0,
            rule_text: None,
        }
    }
    #[test]
    fn continued_entries_do_not_borrow_a_neighbour() {
        let s = site("s", "m.cpp", "lowering-intrinsic-map", "", 2, "");
        let check = |text: &str| table(&source(text), &s, "A", "B");
        assert!(check("StdMap<int,int> m{\n {A,\n B},\n};").is_ok());
        assert!(check("StdMap<int,int> m{\n {A,\n {C,B},\n};").is_err());
        assert!(check("StdMap<int,int> m{\n {A,\n #if X\n B},\n};").is_err());
    }
    fn path(td: &str, body: &str) -> Status {
        let map =
            "const static StdMap<unsigned, StringRef> IntrinsicMap{\n {Intrinsic::x, \"f\"},\n};";
        let alias = "extern \"C\" bool f()\n __attribute__((alias(\"g\")));";
        let tbl = site(
            "llvm",
            "def.td",
            "lowering-tablegen-declaration",
            "int_x",
            1,
            td,
        );
        let m = site(
            "llvm",
            "m.cpp",
            "lowering-intrinsic-map",
            "Intrinsic::x -> f",
            2,
            map,
        );
        let a = site("runtime", "a.h", "lowering-c-alias", "f -> g", 2, alias);
        let t = site("runtime", "t.cpp", "external-symbol", "g", 1, body);
        let c = Candidate {
            generated_call: None,
            tablegen: &tbl,
            lowering: &m,
            runtime_binding: &a,
            target: Some(&t),
        };
        verify(&c, |s| match s.path.as_str() {
            "def.td" => Some(td),
            "m.cpp" => Some(map),
            "a.h" => Some(alias),
            "t.cpp" => Some(body),
            _ => None,
        })
        .status
    }
    #[test]
    fn declaration_and_placeholder_are_not_implementations() {
        let td = "def int_x : Intrinsic<[llvm_i1_ty], []>;";
        assert_eq!(path(td, "extern \"C\" bool g();"), Status::Candidate);
        assert_eq!(
            path(td, "extern \"C\" bool g() { return true; }"),
            Status::StaticMapping
        );
        assert_eq!(
            path(
                "// def int_x : Intrinsic<[],[]>;",
                "extern \"C\" bool g(){}"
            ),
            Status::Excluded
        );
    }
}
