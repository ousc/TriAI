//! Structural source candidates only. A compiler lookup and an AST builder
//! call do not prove dispatch, execution order, or compliance with a spec.
use super::{denominator::Observation, source_inventory::Site};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize, Deserialize)]
struct Method {
    name: String,
    signature: String,
    line: usize,
}
#[derive(Debug, Serialize, Deserialize)]
struct Contract {
    interface: String,
    methods: Vec<Method>,
}
#[derive(Debug, Serialize, Deserialize)]
struct Step {
    method: String,
    variable: String,
    lookup: usize,
    build: usize,
}
#[derive(Debug, Serialize, Deserialize)]
struct Generator {
    interface: String,
    receiver: String,
    helper: String,
    steps: Vec<Step>,
}

fn emit(out: &mut Vec<Observation>, kind: &str, line: usize, data: &impl Serialize) {
    if let Ok(name) = serde_json::to_string(data) {
        out.push(Observation {
            kind: format!("protocol-{kind}"),
            line,
            name,
        });
    }
}
fn ident(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn quoted(s: &str) -> Option<&str> {
    s.strip_prefix('"')?.strip_suffix('"').filter(|s| ident(s))
}

// Remove comments and preprocessor instructions before inspecting syntax.
// Strings survive as single tokens only, including multiline raw literals.
pub(super) fn lex(mut text: &str, mut line: usize) -> Vec<(&str, usize)> {
    let mut tokens = Vec::new();
    while !text.is_empty() {
        let c = text.as_bytes()[0];
        let (len, keep) = if text.starts_with("//") || c == b'#' {
            let mut n = 0;
            for s in text.split_inclusive('\n') {
                n += s.len();
                if !s.trim_end().ends_with('\\') {
                    break;
                }
            }
            (n, false)
        } else if let Some(body) = text.strip_prefix("/*") {
            (body.find("*/").map_or(text.len(), |i| i + 4), false)
        } else if let Some(raw) = text.strip_prefix("R\"") {
            let Some((delim, body)) = raw.split_once('(') else {
                break;
            };
            if delim.len() > 16 {
                break;
            }
            let end = format!("){delim}\"");
            (
                body.find(&end)
                    .map_or(text.len(), |i| text.len() - body.len() + i + end.len()),
                true,
            )
        } else if let Some(body) = text.strip_prefix("\"\"\"") {
            (body.find("\"\"\"").map_or(text.len(), |i| i + 6), true)
        } else if matches!(c, b'"' | b'\'') {
            let mut i = 1;
            while i < text.len() && text.as_bytes()[i] != c {
                i += if text.as_bytes()[i] == b'\\' { 2 } else { 1 };
            }
            ((i + 1).min(text.len()), true)
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            (
                text.bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    .count(),
                true,
            )
        } else {
            (
                text.chars().next().unwrap().len_utf8(),
                !c.is_ascii_whitespace(),
            )
        };
        let (value, rest) = text.split_at(len);
        if keep {
            tokens.push((value, line))
        }
        line += value.bytes().filter(|c| *c == b'\n').count();
        text = rest;
    }
    tokens
}

// Only accept entire contracts of distinct, zero-argument methods with
// explicit return types. Anything outside this subset is left unclassified.
fn contract(tokens: &[(&str, usize)], standalone: bool) -> Option<Contract> {
    let [(name, _), ("{", _), rest @ ..] = tokens else {
        return None;
    };
    let mut rest = rest;
    if !ident(name) {
        return None;
    }
    let mut methods = Vec::new();
    let mut seen = BTreeSet::new();
    while let [
        ("func", line),
        (member, _),
        ("(", _),
        (")", _),
        (":", _),
        (ret, _),
        tail @ ..,
    ] = rest
    {
        if !ident(member) || !ident(ret) || !seen.insert(*member) {
            return None;
        }
        methods.push(Method {
            name: member.to_string(),
            signature: format!("func {member}(): {ret}"),
            line: *line,
        });
        rest = tail;
    }
    if methods.len() < 2 || rest.first()?.0 != "}" || standalone && rest.len() != 1 {
        return None;
    }
    Some(Contract {
        interface: name.to_string(),
        methods,
    })
}
fn markdown(text: &str, out: &mut Vec<Observation>) {
    let rows: Vec<_> = text.lines().collect();
    let mut i = 0;
    let mut comment = false;
    let mut prose = 0;
    while i < rows.len() {
        let row = rows[i].trim();
        i += 1;
        if row.contains("<!--") {
            comment = true
        }
        if comment {
            prose = i;
            if row.contains("-->") {
                comment = false
            }
            continue;
        }
        if !row.starts_with("```") && !row.starts_with("~~~") {
            continue;
        }
        let mark = &row[..3];
        let start = i;
        let before = prose;
        while i < rows.len() && rows[i].trim() != mark {
            i += 1
        }
        if i == rows.len() {
            break;
        }
        let end = i;
        i += 1;
        prose = i;
        if !matches!(row[3..].trim(), "cangjie" | "cj") {
            continue;
        }
        let body = rows[start..end].join("\n");
        let tokens = lex(&body, start + 1);
        let content = match tokens.as_slice() {
            [("public", _), tail @ ..] => tail,
            other => other,
        };
        let [("interface", line), tail @ ..] = content else {
            continue;
        };
        let Some(def) = contract(tail, true) else {
            continue;
        };
        let normative = rows[before..start - 1]
            .iter()
            .rev()
            .take(8)
            .filter(|s| !s.trim().is_empty() && !s.trim().starts_with(":::"))
            .take(1)
            .any(|s| {
                let s = s.replace('`', "");
                let s = s.trim_end_matches([':', '：', ' ']);
                !s.contains("<!--")
                    && !s.contains("-->")
                    && (s.ends_with(&format!("must implement the {} interface", def.interface))
                        || s.ends_with(&format!("必须实现 {} 接口", def.interface)))
            });
        if normative {
            emit(out, "contract", *line, &def)
        }
    }
}
fn compiler(text: &str, out: &mut Vec<Observation>) {
    let tokens = lex(text, 1);
    let mut depth = 0usize;
    let mut groups: BTreeMap<(usize, &str, &str), Vec<Step>> = BTreeMap::new();
    for (i, &(word, line)) in tokens.iter().enumerate() {
        let tail = &tokens[i + 1..];
        if word == "{" {
            depth += 1;
            continue;
        }
        if word == "}" {
            let finished: Vec<_> = groups.keys().filter(|k| k.0 == depth).copied().collect();
            for key in finished {
                let steps = groups.remove(&key).unwrap();
                if steps.len() < 2 || steps.iter().any(|s| s.build == 0) {
                    continue;
                }
                let helper = key.2;
                let interface = &helper["Find".len()..helper.len() - "MemberFunc".len()];
                emit(
                    out,
                    "generator",
                    steps[0].lookup,
                    &Generator {
                        interface: interface.into(),
                        receiver: key.1.into(),
                        helper: helper.into(),
                        steps,
                    },
                );
            }
            depth = depth.saturating_sub(1);
            continue;
        }
        if depth == 0 {
            continue;
        }
        if word == "GetCoreDecl" {
            if let [("(", _), (literal, _), (")", _), ..] = tail {
                if let Some(name) = quoted(literal) {
                    emit(out, "core-lookup", line, &name)
                }
            }
        }
        if word == "auto" {
            if let [
                (var, _),
                ("=", _),
                (helper, _),
                ("(", _),
                (ctx, _),
                (",", _),
                (recv, _),
                (",", _),
                (literal, _),
                (")", _),
                (";", _),
                ..,
            ] = tail
            {
                let Some(method) = quoted(literal) else {
                    continue;
                };
                let Some(iface) = helper
                    .strip_prefix("Find")
                    .and_then(|s| s.strip_suffix("MemberFunc"))
                else {
                    continue;
                };
                if ![iface, *recv, *ctx, *var].into_iter().all(ident) {
                    continue;
                }
                groups
                    .entry((depth, *recv, *helper))
                    .or_default()
                    .push(Step {
                        method: method.to_owned(),
                        variable: var.to_string(),
                        lookup: line,
                        build: 0,
                    });
            }
        } else if word == "CreateCallExpr" {
            if let [
                ("(", _),
                (recv, _),
                (",", _),
                ("*", _),
                (var, _),
                (")", _),
                ..,
            ] = tail
            {
                for ((d, r, _), steps) in &mut groups {
                    if *d == depth && *r == *recv {
                        for step in steps.iter_mut().filter(|s| s.variable == *var) {
                            if step.build == 0 {
                                step.build = line
                            }
                        }
                    }
                }
            }
        } else if ident(word)
            && tail.first().is_some_and(|t| t.0 == "=")
            && tail.get(1).is_none_or(|t| t.0 != "=")
            && tokens[i - 1].0 != "auto"
        {
            groups.retain(|(_, recv, _), steps| {
                *recv != word && !steps.iter().any(|s| s.variable == word)
            });
        }
    }
}

pub fn inspect(path: &str, text: &str) -> Vec<Observation> {
    let mut out = Vec::new();
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "md" | "markdown" | "mdx" if text.contains("interface") => markdown(text, &mut out),
        "cj" if text.contains("interface") => {
            let tokens = lex(text, 1);
            if tokens.iter().enumerate().any(|(i,t)|t.0=="package" &&
                matches!(&tokens[i..], [("package",_),("std",_),(".",_),("core",_),tail @ ..] if tail.first().is_none_or(|x|x.0!=".")))
            {
                for (i, &(word, line)) in tokens.iter().enumerate() {
                    if word == "interface" && i > 0 && tokens[i - 1].0 == "public" {
                        if let Some(def) = contract(&tokens[i + 1..], false) {
                            emit(&mut out, "definition", line, &def)
                        }
                    }
                }
            }
        }
        "cpp" | "cc" | "cxx" | "hpp" | "h"
            if text.contains("GetCoreDecl") || text.contains("MemberFunc") =>
        {
            compiler(text, &mut out)
        }
        _ => {}
    }
    out
}

#[derive(Debug, Serialize)]
pub struct Candidate<'a> {
    pub spec: &'a Site,
    pub definition: &'a Site,
    pub lookup: &'a Site,
    pub generator: &'a Site,
}
#[derive(Debug, Default, Serialize)]
pub struct Search<'a> {
    pub paths: Vec<Candidate<'a>>,
    pub truncated: bool,
    pub examined: usize,
}

pub fn retrieve(sites: &[Site]) -> Search<'_> {
    let mut result = Search::default();
    let mut definitions = BTreeMap::<_, Vec<&Site>>::new();
    let mut lookups = BTreeMap::<_, Vec<&Site>>::new();
    let mut generators = BTreeMap::<_, Vec<&Site>>::new();
    let mut specs = Vec::new();
    for s in sites {
        result.examined += 1;
        match s.kind.as_str() {
            "protocol-contract" | "protocol-definition" => {
                let Ok(contract) = serde_json::from_str::<Contract>(&s.name) else {
                    continue;
                };
                let mut methods = contract
                    .methods
                    .into_iter()
                    .map(|m| (m.name, m.signature))
                    .collect::<Vec<_>>();
                methods.sort();
                let key = (contract.interface, methods);
                if s.kind == "protocol-contract" {
                    specs.push((s, key))
                } else {
                    definitions.entry(key).or_default().push(s)
                }
            }
            "protocol-generator" => {
                let Ok(generator) = serde_json::from_str::<Generator>(&s.name) else {
                    continue;
                };
                let mut names = generator
                    .steps
                    .into_iter()
                    .map(|s| s.method)
                    .collect::<Vec<_>>();
                names.sort();
                generators
                    .entry((generator.interface, names))
                    .or_default()
                    .push(s)
            }
            "protocol-core-lookup" => {
                if let Ok(iface) = serde_json::from_str::<String>(&s.name) {
                    lookups
                        .entry((iface, &s.tree, &s.slot))
                        .or_default()
                        .push(s)
                }
            }
            _ => {}
        }
    }
    for (spec, key) in specs {
        let Some(defs) = definitions.get(&key) else {
            continue;
        };
        let names = key.1.iter().map(|t| t.0.clone()).collect::<Vec<_>>();
        let Some(groups) = generators.get(&(key.0.clone(), names)) else {
            continue;
        };
        for &generator in groups {
            let Some(checks) = lookups.get(&(key.0.clone(), &generator.tree, &generator.slot))
            else {
                continue;
            };
            for &definition in defs {
                if spec.slot == definition.slot
                    || spec.slot == generator.slot
                    || definition.slot == generator.slot
                {
                    continue;
                }
                for &lookup in checks {
                    if result.paths.len() == 4096 {
                        result.truncated = true;
                        return result;
                    }
                    result.paths.push(Candidate {
                        spec,
                        definition,
                        lookup,
                        generator,
                    });
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    const BODY: &str = "interface Buffer {\nfunc flush(): Unit\nfunc ready(): Bool\n}";
    const BUILDER: &str = r#"void generate() {
        auto iface = manager.GetCoreDecl("Buffer");
        auto a = FindBufferMemberFunc(ctx, value, "flush");
        auto b = FindBufferMemberFunc(ctx, value, "ready");
        CreateCallExpr(value, *a);
        ifNode(CreateCallExpr(value, *b));
    }"#;
    fn inventory(def: &str, builder: &str) -> Vec<Site> {
        let doc = format!("The type must implement the Buffer interface:\n```cj\n{BODY}\n```");
        let mut sites = vec![];
        for (path, body) in [
            ("spec.md", doc.as_str()),
            ("api.cj", def),
            ("code.cpp", builder),
        ] {
            for (occurrence, row) in inspect(path, body).into_iter().enumerate() {
                sites.push(Site {
                    tree: "pin".into(),
                    slot: Some(path.into()),
                    path: path.into(),
                    blob: {
                        use sha2::{Digest, Sha256};
                        format!("{:x}", Sha256::digest(body.as_bytes()))
                    },
                    occurrence,
                    line: row.line,
                    kind: row.kind,
                    name: row.name,
                    rule_text: None,
                });
            }
        }
        sites
    }
    #[test]
    fn signature_and_same_receiver_required() {
        let def = format!("package std.core\npublic {BODY}");
        assert_eq!(retrieve(&inventory(&def, BUILDER)).paths.len(), 1);
        assert!(
            retrieve(&inventory(&def.replace("Bool", "Unit"), BUILDER))
                .paths
                .is_empty()
        );
        assert!(
            retrieve(&inventory(&def.replace("core", "core.other"), BUILDER))
                .paths
                .is_empty()
        );
        assert!(
            retrieve(&inventory(&def, &BUILDER.replace("value, *b", "other, *b")))
                .paths
                .is_empty()
        );
    }
    #[test]
    fn rechecks_the_actual_predicate_and_block() {
        let def = format!("package std.core\npublic {BODY}");
        let code=BUILDER.replace("CreateCallExpr(value, *a);","body.emplace_back(CreateCallExpr(value, *a));")
            .replace("ifNode(CreateCallExpr(value, *b));","auto check = CreateIfExpr(CreateUnaryExpr(CreateCallExpr(value, *b), TokenKind::NOT), CreateBlock(std::move(body)));");
        let sites = inventory(&def, &code);
        let search = retrieve(&sites);
        let path = &search.paths[0];
        let proof = verify(path, &code).unwrap();
        assert_eq!(proof.methods.len(), 2);
        assert_eq!(proof.conditions.len(), 1);
        let condition = &proof.conditions[0];
        assert_eq!(condition.predicate, "ready");
        assert!(condition.negated);
        assert_eq!(condition.then_method, "flush");
        assert_eq!(condition.line, 6);
        let other = code.replace("move(body)", "move(other)");
        assert!(verify(path, &other).is_none());
        let sites = inventory(&def, &other);
        let search = retrieve(&sites);
        assert!(
            verify(&search.paths[0], &other)
                .unwrap()
                .conditions
                .is_empty()
        );
    }
    #[test]
    fn examples_and_comments_are_not_contracts_or_calls() {
        assert!(inspect("a.md", &format!("Example:\n```cj\n{BODY}\n```")).is_empty());
        assert!(inspect("a.cpp", &format!("/* {BUILDER} */")).is_empty());
        assert!(
            inspect(
                "a.cpp",
                &format!("auto msg = R\"example({BUILDER})example\";")
            )
            .is_empty()
        );
    }
}

/// Statements about literal declarations and AST-construction sites only.
/// A builder's source order is not an execution order.
#[derive(Debug, Serialize)]
pub struct Verified {
    pub interface: String,
    pub methods: Vec<MethodEvidence>,
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Serialize)]
pub struct MethodEvidence {
    pub signature: String,
    pub spec_line: usize,
    pub definition_line: usize,
    pub lookup_line: usize,
    pub build_line: usize,
}

#[derive(Debug, Serialize)]
pub struct Condition {
    pub predicate: String,
    pub negated: bool,
    pub then_method: String,
    pub line: usize,
}

// Match complete token sequences. The append and consumption must be adjacent,
// so a later mutation of the list cannot be mistaken for the original arm.
fn condition(
    tokens: &[(&str, usize)],
    at: usize,
    generator: &Generator,
    methods: &[MethodEvidence],
    action: &Step,
) -> Option<Condition> {
    let start = at.checked_sub(4)?;
    let list = tokens[start].0;
    if !ident(list) {
        return None;
    }
    let cursor = std::cell::Cell::new(start);
    let take = |expected: &[&str]| {
        let Some(part) = tokens.get(cursor.get()..cursor.get() + expected.len()) else {
            return false;
        };
        if !part.iter().map(|t| t.0).eq(expected.iter().copied()) {
            return false;
        }
        cursor.set(cursor.get() + expected.len());
        true
    };
    if !take(&[
        list,
        ".",
        "emplace_back",
        "(",
        "CreateCallExpr",
        "(",
        &generator.receiver,
        ",",
        "*",
        &action.variable,
        ")",
        ")",
        ";",
    ]) {
        return None;
    }
    if take(&["auto"]) {
        let name = tokens.get(cursor.get())?.0;
        if !ident(name) || !take(&[name, "="]) {
            return None;
        }
    }
    let line = tokens.get(cursor.get())?.1;
    if !take(&["CreateIfExpr", "("]) {
        return None;
    }
    let negated = take(&["CreateUnaryExpr", "("]);
    let predicate = generator.steps.iter().find(|s| {
        s.method != action.method
            && methods
                .iter()
                .any(|m| m.signature == format!("func {}(): Bool", s.method))
            && tokens.get(cursor.get()).is_some_and(|t| t.1 == s.build)
            && take(&[
                "CreateCallExpr",
                "(",
                &generator.receiver,
                ",",
                "*",
                &s.variable,
                ")",
            ])
    })?;
    if negated && !take(&[",", "TokenKind", ":", ":", "NOT", ")"]) {
        return None;
    }
    if !take(&[
        ",",
        "CreateBlock",
        "(",
        "std",
        ":",
        ":",
        "move",
        "(",
        list,
        ")",
        ")",
        ")",
        ";",
    ]) {
        return None;
    }
    Some(Condition {
        predicate: predicate.method.clone(),
        negated,
        then_method: action.method.clone(),
        line,
    })
}

/// Supply a candidate from the replayed, pinned source inventory, and the
/// complete contents of its generator blob. All competing paths stay separate.
/// The raw generator is re-read so no changes to archived observations are needed.
pub fn verify(p: &Candidate<'_>, source: &str) -> Option<Verified> {
    use sha2::{Digest, Sha256};
    if p.generator.blob != format!("{:x}", Sha256::digest(source.as_bytes()))
        || p.spec.kind != "protocol-contract"
        || p.definition.kind != "protocol-definition"
        || p.lookup.kind != "protocol-core-lookup"
        || p.generator.kind != "protocol-generator"
        || p.spec.slot == p.definition.slot
        || p.spec.slot == p.generator.slot
        || p.definition.slot == p.generator.slot
        || p.lookup.tree != p.generator.tree
        || p.lookup.slot != p.generator.slot
    {
        return None;
    }
    let replay = inspect(&p.generator.path, source);
    if replay
        .iter()
        .filter(|s| {
            s.kind == p.generator.kind && s.line == p.generator.line && s.name == p.generator.name
        })
        .count()
        != 1
    {
        return None;
    }
    let spec: Contract = serde_json::from_str(&p.spec.name).ok()?;
    let def: Contract = serde_json::from_str(&p.definition.name).ok()?;
    let lookup: String = serde_json::from_str(&p.lookup.name).ok()?;
    let generator: Generator = serde_json::from_str(&p.generator.name).ok()?;
    if spec.interface != def.interface
        || spec.interface != lookup
        || spec.interface != generator.interface
        || generator.helper != format!("Find{}MemberFunc", spec.interface)
        || spec.methods.len() < 2
        || spec.methods.len() != def.methods.len()
        || spec.methods.len() != generator.steps.len()
    {
        return None;
    }
    let tokens = lex(source, 1);
    let mut methods = vec![];
    let mut seen = BTreeSet::new();
    let mut variables = BTreeSet::new();
    let mut calls = vec![];
    for signature in &spec.methods {
        if !seen.insert(&signature.name) {
            return None;
        }
        let decl = def
            .methods
            .iter()
            .find(|m| m.name == signature.name && m.signature == signature.signature)?;
        let step = generator
            .steps
            .iter()
            .find(|s| s.method == signature.name)?;
        if !variables.insert(&step.variable) || step.lookup > step.build {
            return None;
        }
        let mut matches = tokens.windows(7).enumerate().filter(|(_, w)| {
            w[0].1 == step.build
                && w.iter().map(|v| v.0).eq([
                    "CreateCallExpr",
                    "(",
                    generator.receiver.as_str(),
                    ",",
                    "*",
                    step.variable.as_str(),
                    ")",
                ])
        });
        let (position, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        calls.push((position, step));
        methods.push(MethodEvidence {
            signature: signature.signature.clone(),
            spec_line: signature.line,
            definition_line: decl.line,
            lookup_line: step.lookup,
            build_line: step.build,
        });
    }
    let conditions = calls
        .into_iter()
        .filter_map(|(i, step)| condition(&tokens, i, &generator, &methods, step))
        .collect();
    Some(Verified {
        interface: spec.interface,
        methods,
        conditions,
    })
}
