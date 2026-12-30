//! Independent raw-document inventory. Observations are review obligations,
//! never validated relation edges. Both translations retain physical lines.
//! Repeated references (including two on one line) are distinct occurrences.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub kind: String,
    pub line: usize,
    pub name: String,
}

fn emit(out: &mut Vec<Observation>, kind: &str, line: usize, name: &str) {
    let name = name.trim();
    if !name.is_empty() {
        out.push(Observation {
            kind: kind.into(),
            line,
            name: name.into(),
        });
    }
}

#[derive(Default)]
struct Grammar {
    head: Option<(usize, String)>,
    rhs: bool,
    comment: bool,
    bnf: bool,
}

impl Grammar {
    // ANTLR allows a rule header on a separate line, with comments between
    // the rule name and colon. BNF also permits rules without a semicolon.
    fn scan(&mut self, line: usize, text: &str, out: &mut Vec<Observation>) {
        let bytes = text.as_bytes();
        let mut i = 0;
        if self.bnf && text.contains("::=") && !text.starts_with('|') {
            self.rhs = false;
        }
        while i < bytes.len() {
            if self.comment {
                if bytes[i..].starts_with(b"*/") {
                    self.comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if bytes[i..].starts_with(b"//") {
                break;
            }
            if bytes[i..].starts_with(b"/*") {
                self.comment = true;
                i += 2;
                continue;
            }
            let ch = bytes[i];
            i += 1;
            match ch {
                b'\'' | b'"' | b'[' if ch != b'[' || !self.bnf => {
                    let end = if ch == b'[' { b']' } else { ch };
                    while i < bytes.len() {
                        let c = bytes[i];
                        i += 1;
                        if c == end {
                            break;
                        }
                        if c == b'\\' {
                            i += 1;
                        }
                    }
                }
                b';' => {
                    self.head = None;
                    self.rhs = false;
                }
                b':' | b'=' if !self.rhs => {
                    if let Some((at, name)) = self.head.take() {
                        emit(out, "production", at, &name);
                        self.rhs = true;
                    }
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    let start = i - 1;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || bytes[i] == b'_'
                            || (self.bnf && bytes[i] == b'-'))
                    {
                        i += 1;
                    }
                    let name = &text[start..i];
                    if self.rhs {
                        emit(out, "reference", line, name);
                    } else if name != "fragment" {
                        self.head = Some((line, name.into()));
                    }
                }
                _ => {}
            }
        }
    }
}

// A marked subject at a sentence boundary followed immediately by a
// definition cue. Scope, meaning and applicability still require validation.
fn definition_subject(prefix: &str, tail: &str) -> bool {
    let lead = prefix
        .rsplit(['。', '！', '？', ';', '；', '.'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        lead.as_str(),
        "" | "-" | "+" | "*" | "a" | "an" | "the" | "术语" | "the term"
    ) {
        return false;
    }
    let tail = tail.trim_start();
    [
        "是指",
        "指的是",
        "定义为",
        "被定义为",
        "是一种",
        "是一类",
        "是一个",
    ]
    .iter()
    .any(|cue| {
        tail.strip_prefix(*cue)
            .is_some_and(|s| !s.trim().is_empty())
    }) || [
        "means ",
        "is defined as ",
        "are defined as ",
        "refers to ",
        "denotes ",
    ]
    .iter()
    .any(|cue| {
        tail.get(..cue.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(cue))
            && tail.len() > cue.len()
    })
}

fn prose(out: &mut Vec<Observation>, line: usize, text: &str) {
    let mut visible = String::new();
    let mut defined = false;
    let mut rest = text;
    while let Some(i) = rest.find(['`', '*', '[']) {
        visible.push_str(&rest[..i]);
        rest = &rest[i..];
        let token = if rest.starts_with("**") {
            "**"
        } else if rest.starts_with('`') {
            "`"
        } else if rest.starts_with('[') {
            "["
        } else {
            rest = &rest[1..];
            continue;
        };
        let prefix = &text[..text.len() - rest.len()];
        rest = &rest[token.len()..];
        let close = if token == "[" { "]" } else { token };
        let Some((value, tail)) = rest.split_once(close) else {
            continue;
        };
        rest = tail;
        if token == "[" {
            let Some((_, after)) = rest.strip_prefix('(').and_then(|s| s.split_once(')')) else {
                visible.push_str(value);
                continue;
            };
            rest = after;
        }
        let name = value.trim_matches('`').trim();
        if !name.is_empty() && name.len() <= 160 && name.chars().any(char::is_alphanumeric) {
            emit(out, "term", line, name);
            if token != "[" && definition_subject(prefix, tail) {
                emit(out, "defined_term", line, name);
                defined = true;
            }
        }
        if token == "`" {
            visible.push_str(" _ ");
        } else {
            visible.push_str(name);
        }
    }
    visible.push_str(rest);
    let lower = visible.to_ascii_lowercase();
    let words: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty())
        .collect();
    let contains = |keys: &[&str]| keys.iter().any(|k| lower.contains(k));
    let word = |keys: &[&str]| words.iter().any(|w| keys.contains(w));
    // Exclude quoted keywords such as `if` from the role detector.
    if contains(&[
        "如果",
        "只有在",
        "仅当",
        "当且仅当",
        "前提是",
        "只要",
        "provided that",
    ]) || lower.starts_with('若')
        || (lower.starts_with('当') && lower.contains('时'))
        || word(&["if", "whenever", "when"])
    {
        emit(out, "condition", line, text);
    }
    if contains(&["除非", "除外", "例外", "不适用于", "does not apply to"])
        || (lower.contains('除') && lower.contains("以外"))
        || word(&["except", "unless", "excluding"])
    {
        emit(out, "exception", line, text);
    }
    if contains(&[
        "必须",
        "不得",
        "不能",
        "不允许",
        "禁止",
        "只允许",
        "只支持",
        "只能",
        "不可",
        "应当",
        "不应",
        "要求",
        "需要",
        "编译错误",
        "编译时错误",
        "不支持",
        "may only",
        "may not",
        "not allowed",
        "not permitted",
        "not supported",
        "compile-time error",
    ]) || word(&[
        "must",
        "shall",
        "should",
        "cannot",
        "required",
        "requires",
        "forbidden",
        "prohibited",
    ]) {
        emit(out, "obligation", line, text);
    }
    if defined
        || contains(&[
            "是指",
            "定义为",
            "称为",
            "叫做",
            "指的是",
            "是一个",
            "是一种",
            "是一类",
            "被定义",
            "is defined as",
            "are defined as",
            "refers to",
            "is called",
            "denotes ",
        ])
        || (text.contains("**") && contains(&["是", "标识", "表示", " is ", " are ", " identify "]))
    {
        emit(out, "definition", line, text);
    }
    if (contains(&[
        "作用域",
        "遮盖",
        "名字绑定",
        "引入名称",
        "引入名字",
        "名称绑定",
    ]) || word(&[
        "scope",
        "scopes",
        "shadowing",
        "shadowed",
        "binds",
        "binding",
    ])) && (contains(&[
        "声明", "名字", "名称", "可见", "访问", "引入", "开始", "结束", "遮盖", "绑定",
    ]) || word(&[
        "name",
        "names",
        "visible",
        "declaration",
        "declared",
        "begins",
        "ends",
        "introduces",
        "parameter",
        "variable",
    ])) {
        emit(out, "binding", line, text);
    }
}

/// Inventory a single raw Markdown file. No use of producer output, a
/// previously built symbol table, or a workspace checkout.
pub fn inventory(path: &str, text: &str) -> Vec<Observation> {
    with_context(path,text).0
}
// Context is indexed separately so navigation does not change the independent
// denominator or shift the identities of existing occurrences.
pub(super) fn with_context(path:&str,text:&str)->(Vec<Observation>,Vec<Observation>) {
    let mut context=Vec::new();
    let mut out = Vec::new();
    if !matches!(
        path.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "md" | "mdx" | "markdown" | "mdown"
    ) {
        return (out,context);
    }
    let mut fence: Option<(char, usize, Option<Grammar>)> = None;
    let mut comment = false;
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let mut body = raw.trim_start_matches('\u{feff}').trim();
        while let Some(inner) = body.strip_prefix('>') {
            body = inner.trim_start();
        }
        if let Some((mark, size, grammar)) = &mut fence {
            if body.len() >= *size && body.chars().all(|c| c == *mark) {
                fence = None;
            } else if let Some(scanner) = grammar {
                scanner.scan(line, body, &mut out);
            }
            continue;
        }
        if comment || body.contains("<!--") {
            let mut tail = body;
            loop {
                if comment {
                    let Some((_, after)) = tail.split_once("-->") else {
                        break;
                    };
                    comment = false;
                    tail = after;
                } else if let Some((before, after)) = tail.split_once("<!--") {
                    prose(&mut out, line, before);
                    comment = true;
                    tail = after;
                } else {
                    prose(&mut out, line, tail);
                    break;
                }
            }
            continue;
        }
        if body.starts_with("```") || body.starts_with("~~~") {
            let mark = body.as_bytes()[0] as char;
            let info = body.trim_start_matches(mark);
            let tag = info
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let grammar = match tag.as_str() {
                "antlr" | "antlr4" | "g4" => Some(Grammar::default()),
                "bnf" | "ebnf" => Some(Grammar {
                    bnf: true,
                    ..Grammar::default()
                }),
                _ => None,
            };
            fence = Some((mark, body.len() - info.len(), grammar));
        } else if let Some(title) = body.strip_prefix('#') {
            let title = title.trim_start_matches('#').trim();
            let (zh, en) = title.split_once(":en{").unwrap_or((title, ""));
            emit(&mut out, "heading", line, zh.trim_matches('`'));
            emit(
                &mut out,
                "heading",
                line,
                en.trim_end_matches("}:").trim_matches('`'),
            );
        } else if !body.is_empty() && !body.starts_with(":::") {
            let start=out.len();
            prose(&mut out, line, body);
            if !body.starts_with(['|','!']) && body.len()<=4096 &&
                !out[start..].iter().any(|s|matches!(s.kind.as_str(),"condition"|"binding"|"obligation"|"exception"|"definition")) {
                emit(&mut context,"prose-anchor",line,body);
            }
        }
    }
    out.sort_by_key(|row| row.line);
    (out,context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_subjects_and_rule_roles_do_not_promote_mentions() {
        let text = "**名称**是一种标记。\n- `private import` means visible here.\n如果 `x` 是一个参数，除非另有规定。\nThe example uses `x` defined elsewhere.\n`if` and `unless`\n[Link](url) means nothing.";
        let rows = inventory("rules.md", text);
        let names = |kind: &str| {
            rows.iter()
                .filter(|r| r.kind == kind)
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("defined_term"), ["名称", "private import"]);
        assert!(names("term").contains(&"private import"));
        assert_eq!(names("condition"), ["如果 `x` 是一个参数，除非另有规定。"]);
        assert_eq!(names("exception"), names("condition"));
    }

    #[test]
    fn physical_lines_include_translations_but_not_examples() {
        let text = "# 名字:en{Names}:\r\n**声明**是一种引入名称的语法。\r\n:::en\nA name must be visible in its scope.\n:::\n```cangjie [1:zh]\n// 必须声明 `x`\n```\n<!-- must -->\n`must`\n";
        let rows = inventory("docs/chapter.md", text);
        assert!(rows.iter().any(|r| r.name == "Names" && r.line == 1));
        assert!(rows.iter().any(|r| r.kind == "definition" && r.line == 2));
        assert!(rows.iter().any(|r| r.kind == "binding" && r.line == 4));
        assert_eq!(
            rows.iter()
                .filter(|r| r.kind == "obligation")
                .map(|r| r.line)
                .collect::<Vec<_>>(),
            [4]
        );
        assert!(inventory("file.cj", text).is_empty());
    }

    #[test]
    fn grammar_tracks_rule_lines_and_ignores_terminals_and_comments() {
        let rows = inventory(
            "grammar.md",
            "```antlr4\nfragment Byte\n // notARule\n : [a-z] 'name' Digit Digit ;\nDigit: '//' | '\\'' ;\n```\n~~~bnf\n<root> ::= <name>\n<name> ::= 'word'\n~~~",
        );
        let list: Vec<_> = rows
            .iter()
            .map(|r| (r.kind.as_str(), r.line, r.name.as_str()))
            .collect();
        assert_eq!(
            list,
            vec![
                ("production", 2, "Byte"),
                ("reference", 4, "Digit"),
                ("reference", 4, "Digit"),
                ("production", 5, "Digit"),
                ("production", 8, "root"),
                ("reference", 8, "name"),
                ("production", 9, "name")
            ]
        );
    }
}
