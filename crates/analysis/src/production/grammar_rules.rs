//! ANTLR grammar evidence, at the level of quoted tokens, not a runtime
//! recognizer. Parser predicates, actions, lexer sets and external definitions
//! have unknown effects. No proof about compiler acceptance follows from this.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Serialize)]
pub struct Report {
    pub document: String,
    pub context: Option<String>,
    pub rules: Vec<Rule>,
    pub incomplete_lines: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub line: usize,
    pub end_line: usize,
    /// Digest of tokens without spacing or comments. Does not bind references.
    pub content: String,
    pub supported: bool,
    pub references: Vec<Reference>,
    pub nullable: Option<bool>,
    /// A shortest derivation in literal tokens, only if the optimum is proved.
    pub witness: Option<Vec<String>>,
    /// None means no finite derivation even allowing unknowns to be empty.
    pub minimum_lower_bound: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Reference {
    pub line: usize,
    pub name: String,
    pub status: &'static str,
    pub targets: Vec<String>,
    pub glossary_lines: Vec<usize>,
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    line: usize,
}
fn digest(v: impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&v).expect("grammar data"))
    )
}

// Retain line coordinates, including those inside a multiline comment.
fn lex(source: &str, first: usize) -> Vec<Token> {
    let mut result = vec![];
    let mut pos = 0;
    let mut line = first;
    while pos < source.len() {
        let s = &source[pos..];
        let first = s.chars().next().unwrap();
        if first.is_whitespace() {
            line += usize::from(first == '\n');
            pos += first.len_utf8();
            continue;
        }
        if s.starts_with("//") {
            pos += s.find('\n').unwrap_or(s.len());
            continue;
        }
        if let Some(comment) = s.strip_prefix("/*") {
            if let Some(end) = comment.find("*/") {
                line += comment[..end].matches('\n').count();
                pos += 4 + end;
                continue;
            }
            result.push(Token {
                text: "<unclosed-comment>".into(),
                line,
            });
            break;
        }
        let mut len = first.len_utf8();
        if first == '\'' || first == '"' || first == '[' {
            let close = if first == '[' { ']' } else { first };
            let mut escape = false;
            for c in s[len..].chars() {
                if c == '\n' {
                    break;
                }
                len += c.len_utf8();
                if escape {
                    escape = false
                } else if c == '\\' {
                    escape = true
                } else if c == close {
                    break;
                }
            }
        } else if first.is_ascii_alphanumeric() || first == '_' {
            len = s
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
        }
        result.push(Token {
            text: s[..len].into(),
            line,
        });
        pos += len;
    }
    result
}

#[derive(Debug)]
enum Expr {
    Token(String),
    TokenRef(usize),
    Ref(usize),
    Sequence(Vec<Expr>),
    Either(Vec<Expr>),
    Unknown,
}

fn identifier(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}
struct Parser<'a> {
    parser_rule: bool,
    rest: &'a [Token],
    refs: Vec<Reference>,
}
impl Parser<'_> {
    fn take(&mut self, s: &str) -> bool {
        if self.rest.first().is_some_and(|t| t.text == s) {
            self.rest = &self.rest[1..];
            true
        } else {
            false
        }
    }
    fn parse(&mut self, depth: usize) -> Option<Expr> {
        if depth > 64 {
            return None;
        }
        let mut choices = vec![];
        loop {
            let mut seq = vec![];
            while let Some((token, tail)) = self.rest.split_first() {
                let text = token.text.as_str();
                if matches!(text, "|" | ")") {
                    break;
                }
                self.rest = tail;
                let mut atom = if text == "(" {
                    let nested = self.parse(depth + 1)?;
                    if !self.take(")") {
                        return None;
                    }
                    nested
                } else if identifier(text) {
                    let index = self.refs.len();
                    self.refs.push(Reference {
                        line: token.line,
                        name: text.into(),
                        status: "unbound",
                        targets: vec![],
                        glossary_lines: vec![],
                    });
                    if self.parser_rule && text.as_bytes()[0].is_ascii_uppercase() {
                        Expr::TokenRef(index)
                    } else {
                        Expr::Ref(index)
                    }
                } else if text.len() > 2
                    && (text.starts_with('\'') && text.ends_with('\'')
                        || text.starts_with('"') && text.ends_with('"'))
                {
                    Expr::Token(text[1..text.len() - 1].to_owned())
                } else {
                    return None;
                };
                // For minimum length and nullability, '+' is one occurrence,
                // '*' and '?' admit epsilon. Greediness does not affect either.
                if self.take("?") || self.take("*") {
                    atom = Expr::Sequence(vec![]);
                    self.take("?");
                } else if self.take("+") {
                    self.take("?");
                }
                seq.push(atom);
            }
            choices.push(Expr::Sequence(seq));
            if !self.take("|") {
                break;
            }
        }
        Some(Expr::Either(choices))
    }
}
struct Item {
    rule: Rule,
    expr: Expr,
    edges: Vec<Option<usize>>,
}

// Only a glossary immediately attached to the fence can declare holes.
// Keep translations as separate spans rather than choosing one by language.
fn glossary(lines: &[&str], after: usize) -> BTreeMap<String, Vec<usize>> {
    let mut entries = BTreeMap::<String, Vec<usize>>::new();
    let mut intro = false;
    for (n, line) in lines.iter().enumerate().skip(after) {
        let line = line.trim();
        if line.is_empty() || matches!(line, ":::" | ":::en" | ":::zh") {
            continue;
        }
        if entries.is_empty()
            && matches!(
                line.trim_end_matches([':', '：']),
                "其中" | "where" | "Where"
            )
        {
            intro = true;
            continue;
        }
        if !intro {
            break;
        }
        let Some((name, tail)) = line.strip_prefix("- `").and_then(|s| s.split_once('`')) else {
            break;
        };
        if identifier(name)
            && (tail.trim_start().starts_with("是") || tail.trim_start().starts_with("is "))
        {
            entries.entry(name.to_string()).or_default().push(n + 1);
        }
    }
    entries
}

fn collect(text: &str, doc: &str, gaps: &mut Vec<usize>) -> Vec<Item> {
    let mut items = vec![];
    let mut fence = None;
    let mut body = String::new();
    let mut blocks = vec![];
    let lines = text.lines().collect::<Vec<_>>();
    let mut fenced = false;
    for (i, row) in text.lines().enumerate() {
        let s = row.trim();
        if let Some((mark, count, first, grammar)) = fence {
            if s.len() >= count && s.chars().all(|c| c == mark) {
                if grammar {
                    blocks.push((lex(&body, first), glossary(&lines, i + 1)));
                    body.clear();
                }
                fence = None;
            } else if grammar {
                body.push_str(row);
                body.push('\n');
            }
        } else if s.starts_with("```") || s.starts_with("~~~") {
            fenced = true;
            let mark = s.chars().next().unwrap();
            let info = s.trim_start_matches(mark);
            let grammar = matches!(
                info.split_whitespace().next(),
                Some("antlr4" | "antlr" | "g4")
            );
            fence = Some((mark, s.len() - info.len(), i + 2, grammar));
        }
    }
    if let Some((_, _, line, true)) = fence {
        gaps.push(line - 1)
    }
    if !fenced
        && text.lines().any(|l| {
            l.trim_start().starts_with(':')
                || l.split_once(':')
                    .is_some_and(|(name, _)| identifier(name.trim()) && !name.trim().contains(' '))
        })
    {
        blocks.push((lex(text, 1), BTreeMap::new()));
    }
    for (block, holes) in blocks {
        let mut tokens = &block[..];
        while let Some(first) = tokens.first() {
            let Some(end) = tokens.iter().position(|t| t.text == ";") else {
                gaps.push(first.line);
                break;
            };
            let end_line = tokens[end].line;
            let part = &tokens[..end];
            tokens = &tokens[end + 1..];
            let start = usize::from(first.text == "fragment");
            let [head, colon, rhs @ ..] = &part[start..] else {
                gaps.push(first.line);
                continue;
            };
            if !identifier(&head.text) || colon.text != ":" {
                gaps.push(first.line);
                continue;
            }
            let mut parser = Parser {
                parser_rule: head.text.as_bytes()[0].is_ascii_lowercase(),
                rest: rhs,
                refs: vec![],
            };
            let parsed = parser.parse(0).filter(|_| parser.rest.is_empty());
            let supported = parsed.is_some();
            if !supported {
                gaps.push(first.line);
            }
            for r in &mut parser.refs {
                if let Some(spans) = holes.get(&r.name) {
                    r.status = "placeholder";
                    r.glossary_lines = spans.clone();
                }
            }
            let rule = Rule {
                id: digest(("grammar-site/1", doc, head.line, items.len(), &head.text)),
                name: head.text.clone(),
                line: head.line,
                end_line,
                content: digest((
                    "antlr-body/1",
                    start,
                    rhs.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
                )),
                supported,
                references: parser.refs,
                nullable: None,
                witness: None,
                minimum_lower_bound: None,
            };
            items.push(Item {
                rule,
                expr: parsed.unwrap_or(Expr::Unknown),
                edges: vec![],
            });
        }
    }
    items
}

// Optimistic lower bounds allow unresolved rules to derive epsilon.
// Concrete derivations cannot traverse an unresolved edge. Equality proves
// minimality without requiring unrelated alternatives to be complete.
#[derive(Clone, Default, PartialEq)]
struct Bounds {
    min: Option<usize>,
    proof: Option<Vec<String>>,
}
impl Bounds {
    fn unknown() -> Self {
        Self {
            min: Some(0),
            proof: None,
        }
    }
    fn shortest<T>(a: Option<T>, b: Option<T>, size: impl Fn(&T) -> usize) -> Option<T> {
        match (a, b) {
            (Some(x), Some(y)) => Some(if size(&x) <= size(&y) { x } else { y }),
            (x, y) => x.or(y),
        }
    }
    fn join(self, other: Self) -> Self {
        Self {
            min: Self::shortest(self.min, other.min, |v| *v),
            proof: Self::shortest(self.proof, other.proof, Vec::len),
        }
    }
}
fn evaluate(expr: &Expr, edges: &[Option<usize>], state: &[Bounds]) -> Bounds {
    match expr {
        Expr::Unknown => Bounds::unknown(),
        Expr::Token(s) => Bounds {
            min: Some(1),
            proof: Some(vec![s.clone()]),
        },
        // In a parser rule a bound lexer symbol consumes one token, even
        // when its spelling depends on a character class or a lexer mode.
        // Do not synthesize a spelling if no one-literal witness exists.
        Expr::TokenRef(i) => edges[*i]
            .map(|j| Bounds {
                min: Some(1),
                proof: state[j].proof.clone().filter(|s| s.len() == 1),
            })
            .unwrap_or_else(Bounds::unknown),
        Expr::Ref(i) => edges[*i]
            .map(|j| state[j].clone())
            .unwrap_or_else(Bounds::unknown),
        Expr::Either(xs) => xs.iter().fold(Bounds::default(), |best, e| {
            best.join(evaluate(e, edges, state))
        }),
        Expr::Sequence(xs) => {
            let mut value = Bounds {
                min: Some(0),
                proof: Some(vec![]),
            };
            for x in xs {
                let child = evaluate(x, edges, state);
                value.min = value.min.zip(child.min).map(|(a, b)| a.saturating_add(b));
                value.proof = value.proof.zip(child.proof).and_then(|(mut a, b)| {
                    if a.len() + b.len() > 256 {
                        return None;
                    }
                    a.extend(b);
                    Some(a)
                });
            }
            value
        }
    }
}

/// One source scope. Never implicitly bind a name across files.
pub fn inspect(text: &str) -> Report {
    solve(text, None)
}

/// Explicit fallback scope supplied by the host. The provider cannot see
/// names from the importing document. Both digests must be pinned on reuse.
pub fn inspect_with_context(text: &str, context: &str) -> Report {
    solve(text, Some(context))
}

fn solve(text: &str, context: Option<&str>) -> Report {
    let document = format!("{:x}", Sha256::digest(text.as_bytes()));
    let mut incomplete_lines = vec![];
    let mut items = collect(text, &document, &mut incomplete_lines);
    let local = items.len();
    let context = context.map(|source| {
        let id = format!("{:x}", Sha256::digest(source.as_bytes()));
        items.extend(collect(source, &id, &mut vec![]));
        id
    });
    let mut map = BTreeMap::<(bool, String), Vec<usize>>::new();
    for (i, item) in items.iter().enumerate() {
        map.entry((i < local, item.rule.name.clone()))
            .or_default()
            .push(i);
    }
    let ids = items
        .iter()
        .map(|item| item.rule.id.clone())
        .collect::<Vec<_>>();
    let mut reverse = vec![vec![]; items.len()];
    for (i, item) in items.iter_mut().enumerate() {
        for r in &mut item.rule.references {
            if r.status == "placeholder" {
                item.edges.push(None);
                continue;
            }
            let hits = map
                .get(&(i < local, r.name.clone()))
                .or_else(|| map.get(&(false, r.name.clone())))
                .map(Vec::as_slice)
                .unwrap_or_default();
            r.targets = hits.iter().map(|&j| ids[j].clone()).collect();
            item.edges.push(match hits {
                [] => None,
                [j] => {
                    r.status = if *j < local { "local" } else { "context" };
                    reverse[*j].push(i);
                    Some(*j)
                }
                _ => {
                    r.status = "ambiguous";
                    None
                }
            });
        }
    }
    let mut queue = (0..items.len()).collect::<VecDeque<_>>();
    let mut queued = vec![true; items.len()];
    let mut state = vec![Bounds::default(); items.len()];
    while let Some(i) = queue.pop_front() {
        queued[i] = false;
        let item = &items[i];
        let next = state[i]
            .clone()
            .join(evaluate(&item.expr, &item.edges, &state));
        if next != state[i] {
            state[i] = next;
            for &j in &reverse[i] {
                if !queued[j] {
                    queue.push_back(j);
                    queued[j] = true;
                }
            }
        }
    }
    let rules = items
        .into_iter()
        .zip(state)
        .take(local)
        .map(|(item, b)| {
            let mut rule = item.rule;
            rule.minimum_lower_bound = b.min;
            rule.witness = b.proof.filter(|s| Some(s.len()) == b.min);
            rule.nullable = if b.min != Some(0) {
                Some(false)
            } else {
                rule.witness.as_ref().map(Vec::is_empty)
            };
            rule
        })
        .collect();
    Report {
        document,
        context,
        rules,
        incomplete_lines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortest_proof_scoped_and_recursive() {
        let doc = "```antlr4\nlist: '[' items ']';\nempty: '[' items? ']';\n```";
        let p = inspect(doc);
        assert!(p.rules[0].witness.is_none());
        assert_eq!(p.rules[0].references[0].status, "unbound");
        assert_eq!(p.rules[1].witness.as_ref().unwrap(), &["[", "]"]);
        let p = inspect_with_context(doc, "items: next | items ',' next; next: 'a';");
        assert_eq!(p.rules[0].witness.as_ref().unwrap(), &["[", "a", "]"]);
        let p = inspect_with_context(doc, "items: 'a'; items: 'b';");
        assert_eq!(p.rules[0].references[0].status, "ambiguous");
        assert!(p.rules[0].witness.is_none());
    }
    #[test]
    fn lexer_spelling_unknown_still_requires_a_parser_token() {
        let p = inspect("num: Digit; Digit: [0-9];");
        assert_eq!(p.rules[0].nullable, Some(false));
        assert_eq!(p.rules[0].minimum_lower_bound, Some(1));
        assert!(p.rules[0].witness.is_none());
        assert!(p.rules[1].nullable.is_none());
    }
    #[test]
    fn identity_nullable_and_incomplete() {
        let p = inspect("a: b; b: a | ; c: b; d: d; e: missing | 'a'; f: [0-9];");
        assert_eq!(p.rules[0].content, p.rules[2].content);
        assert_ne!(p.rules[0].id, p.rules[2].id);
        assert_eq!(p.rules[0].nullable, Some(true));
        assert_eq!(p.rules[3].nullable, Some(false));
        assert!(p.rules[3].witness.is_none());
        assert_eq!(p.rules[4].nullable, None);
        assert!(p.rules[4].witness.is_none());
        assert!(!p.rules[5].supported);
    }
}

/// A word accepted by one bound production and strictly shorter than any
/// possible word of the other. No ordering between the documents is implied.
pub fn shorter_witness<'a>(accept: &'a Rule, reject: &Rule) -> Option<&'a [String]> {
    let word = accept.witness.as_deref()?;
    (accept.name == reject.name && word.len() < reject.minimum_lower_bound?).then_some(word)
}

#[test]
fn compare_pinned_grammars() {
    let Ok(root) = std::env::var("TRIAI_GRAMMAR_ROOT") else {
        return;
    };
    let read =
        |name: &str| std::fs::read_to_string(std::path::Path::new(&root).join(name)).unwrap();
    let glossary = inspect(&read("Chapter_14_Metaprogramming.md"));
    assert_eq!(
        glossary
            .rules
            .iter()
            .flat_map(|r| &r.references)
            .filter(|r| r.status == "placeholder")
            .map(|r| &r.name)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    let chapter = read("Chapter_03_Names_Scope_and_Variables.md");
    let appendix = read("Chapter_Appendix_BNF.md");
    let a = inspect(&appendix);
    let b = inspect_with_context(&chapter, &appendix);
    let local = inspect(&chapter);
    fn at(report: &Report, line: usize) -> &Rule {
        report.rules.iter().find(|r| r.line == line).unwrap()
    }
    assert_eq!(at(&a, 1562).nullable, Some(false));
    assert_eq!(at(&b, 206).references[0].targets, [at(&a, 1562).id.clone()]);
    assert!(shorter_witness(at(&a, 1554), at(&local, 206)).is_none());
    let word = shorter_witness(at(&a, 1554), at(&b, 206)).unwrap();
    assert_eq!(word, ["{", "}"]);
    eprintln!(
        "grammar rules={} incomplete={:?} witness={word:?} other minimum={:?}",
        a.rules.len(),
        a.incomplete_lines,
        at(&b, 206).minimum_lower_bound
    );
}

#[test]
fn prose_holes_never_import_a_namesake() {
    let doc = "~~~antlr4\nitem: Name;\n~~~\nwhere:\n- ";
    let doc = format!(
        "{doc}{}Name{} is a label.\n~~~antlr4\nother: Name;\n~~~",
        '`', '`'
    );
    let r = inspect_with_context(&doc, "Name: 'x';");
    assert_eq!(r.rules[0].references[0].glossary_lines, [5]);
    assert!(r.rules[0].witness.is_none());
    assert_eq!(r.rules[1].references[0].status, "context");
}
