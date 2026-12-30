//! Local S14 obligations. Search terms can order a proposal; only aligned roles,
//! source spans and a checked predicate may witness a local comparison.
//! This never establishes the applicability of a revision or coverage of entries.
use super::*;
use std::cmp::Reverse;
#[path = "predicate.rs"]
mod predicate;
pub use predicate::audit;

pub const VERSION: &str = "typed-operand-pairing-7";
const MAX_ASSIGNMENTS: usize = 32;

// These are one-way *search* expansions. In particular, the byte size, count
// and length of an object are not interchangeable in the matching graph.
const EXPANSIONS: &[(&str, &str)] = &[
    ("长度", "length size count"),
    ("个数", "count size"),
    ("数量", "count size"),
    ("元素", "element elem child children"),
    ("容器", "container collection"),
    ("索引", "index idx"),
    ("下标", "index idx subscript"),
    ("维度", "dimension dim"),
    ("范围", "range bound"),
    ("越界", "bounds bound range overflow index"),
    ("字节", "byte bytes"),
    ("溢出", "overflow"),
    ("上限", "upper max"),
    ("下限", "lower min"),
    ("最大", "maximum max"),
    ("最小", "minimum min"),
    ("字面量", "literal lit"),
    ("表达式", "expression expr"),
    ("语句", "statement stmt"),
    ("语法", "syntax parse"),
    ("类型", "type ty"),
    ("约束", "constraint bound"),
    ("类型检查", "typecheck check"),
    ("推断", "infer inference"),
    ("推导", "infer deduce"),
    ("转换", "convert cast conversion"),
    ("整数", "integer int"),
    ("布尔", "boolean bool"),
    ("浮点", "float floating"),
    ("常量", "constant const"),
    ("变量", "variable var"),
    ("属性", "property field"),
    ("成员", "member field"),
    ("字段", "field"),
    ("函数", "function func"),
    ("泛型", "generic"),
    ("实例化", "instantiate instance"),
    ("构造", "construct init"),
    ("参数", "parameter param argument arg"),
    ("实参", "argument arg actual"),
    ("形参", "parameter param formal"),
    ("返回", "return ret"),
    ("调用", "call invoke"),
    ("签名", "signature"),
    ("传递", "pass"),
    ("引用", "reference ref"),
    ("指针", "pointer ptr"),
    ("修改", "modify mutable"),
    ("赋值", "assign assignment"),
    ("定义", "define definition"),
    ("声明", "declaration decl"),
    ("遮盖", "shadow hide"),
    ("作用域", "scope"),
    ("重载", "overload"),
    ("决议", "resolve resolution"),
    ("优先", "priority prefer"),
    ("访问", "access"),
    ("捕获", "capture"),
    ("可见", "visible visibility"),
    ("私有", "private"),
    ("扩展", "extend extension"),
    ("接口", "interface"),
    ("枚举", "enum"),
    ("模式", "pattern match"),
    ("静态", "static"),
    ("异常", "exception"),
    ("抛出", "throw"),
    ("编译", "compile"),
    ("报错", "diagnostic error diag"),
    ("诊断", "diagnostic diag"),
    ("运行时", "runtime"),
    ("生成", "generate emit"),
    ("比较", "compare cmp"),
    ("等于", "equal eq"),
    ("相等", "equal eq"),
    ("一致", "match equal"),
    ("不同", "different mismatch"),
    ("初始化", "init initialize"),
    ("读取", "read load"),
    ("写入", "write store"),
    ("互操作", "interop foreign"),
];
fn push_key(out: &mut Vec<String>, word: &str) {
    if word.len() < 2 && !word.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return;
    }
    let w = word.to_ascii_lowercase();
    let aliases: &[&str] = match w.as_str() {
        "size" | "length" | "len" | "count" => &["length", "size", "count"],
        "idx" | "index" | "indices" => &["idx", "index"],
        "type" | "ty" => &["type", "ty"],
        "diagnose" | "diagnostic" | "diag" => &["diagnostic", "diag"],
        "element" | "elem" => &["element", "elem"],
        "argument" | "arg" | "args" => &["argument", "arg"],
        "parameter" | "param" | "params" => &["parameter", "param"],
        "literal" | "lit" => &["literal", "lit"],
        "check" | "chk" => &["check", "chk"],
        "function" | "func" => &["function", "func"],
        "declaration" | "decl" => &["declaration", "decl"],
        _ => &[],
    };
    for alias in aliases {
        if *alias != w {
            out.push((*alias).into())
        }
    }
    out.push(w);
}

/// Stable retrieval features only. Split acronym runs before a final capital
/// followed by lowercase, while retaining the entire original compound.
pub fn keys(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in s
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|t| !t.is_empty())
    {
        if word.contains('_') {
            push_key(&mut out, word)
        }
        for id in word.split('_').filter(|x| !x.is_empty()) {
            push_key(&mut out, id);
            let bytes = id.as_bytes();
            let mut start = 0;
            for i in 1..bytes.len() {
                if bytes[i].is_ascii_uppercase()
                    && (!bytes[i - 1].is_ascii_uppercase()
                        || bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase))
                {
                    push_key(&mut out, &id[start..i]);
                    start = i;
                }
            }
            if start > 0 {
                push_key(&mut out, &id[start..]);
            }
            for suffix in [
                "Ty", "Type", "Decl", "Expr", "Node", "Kind", "Literal", "Builder", "Impl",
            ] {
                if let Some(base) = id.strip_suffix(suffix) {
                    push_key(&mut out, base);
                }
            }
            for prefix in [
                "Is", "Has", "Can", "Get", "Set", "Check", "Chk", "Parse", "Create", "Make",
            ] {
                if let Some(base) = id
                    .strip_prefix(prefix)
                    .filter(|b| b.as_bytes().first().is_some_and(u8::is_ascii_uppercase))
                {
                    push_key(&mut out, base);
                }
            }
        }
    }
    if !s.is_ascii() {
        for &(pattern, terms) in EXPANSIONS {
            if s.contains(pattern) {
                out.extend(terms.split_ascii_whitespace().map(String::from));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn known(s: &str) -> bool {
    !matches!(s, "" | "unknown")
}
fn numeric(s: &str) -> Option<i128> {
    let n = s.trim().trim_matches('`');
    // Do not silently remove casts, suffixes, unsignedness or character literals.
    if n.trim_start_matches(['+', '-']).starts_with('0')
        && n.trim_start_matches(['+', '-']).len() > 1
    {
        return None;
    }
    n.parse().ok()
}
fn slots(d: &Duty) -> Vec<usize> {
    let mut slots = Vec::new();
    for (i, r) in d.roles.iter().enumerate() {
        if !matches!(
            r.kind.as_str(),
            "declared"
                | "actual"
                | "index"
                | "element"
                | "type"
                | "limit"
                | "parameter"
                | "argument"
                | "return"
                | "field"
                | "value"
                | "constant"
                | "receiver"
        ) {
            continue;
        }
        if slots.iter().any(|&j: &usize| d.roles[j] == *r) {
            continue;
        }
        if slots.len() == MAX_ASSIGNMENTS {
            slots.push(i);
            break;
        }
        slots.push(i)
    }
    slots.sort_by_key(|&i| d.roles[i].span.start);
    slots
}
fn evidence(s: &Slice, j: usize) -> impl Iterator<Item = (&str, &Role)> {
    s.sources.iter().filter_map(move |a| {
        let (kind, id) = a.kind.split_once(':')?;
        (id.parse::<usize>().ok() == Some(j)
            && a.span.start < a.span.end
            && !a.span.text.is_empty())
        .then_some((kind, a))
    })
}
fn source_bound(s: &Slice, j: usize) -> bool {
    evidence(s, j).any(|(kind, _)| {
        matches!(
            kind,
            "parameter" | "definition" | "argument" | "return" | "constant"
        )
    })
}
#[derive(Clone, Copy)]
struct Edge {
    j: usize,
    role: bool,
    source: bool,
    spelling: bool,
}
// A projected type descriptor is distinct from the type *of* an arbitrary
// argument. Only definitions belonging to that operand supply its value.
// Explicit integer tags must be unique and preserve width and signedness.
fn type_operand(a: &Role, b: &Role, j: usize, s: &Slice) -> bool {
    let name = b.span.text.trim();
    let wanted = a.span.text.trim().trim_matches('`');
    if numeric(name).is_some() {
        return false;
    }
    let mut descriptor = b.kind == "type" || b.unit == "type";
    // A local's spelling can suggest a type, but a rename must not
    // invalidate a definition or establish a missing width.
    let mut tag = None;
    for (kind, r) in evidence(s, j) {
        if r.owner != name && r.owner != b.owner {
            continue;
        }
        if kind == "type" {
            let ty = r.span.text.trim().trim_end_matches(['&', '*', ' ']);
            descriptor |= ty.ends_with("Type") || ty.ends_with("Ty") || ty.ends_with("Kind");
            continue;
        }
        if !matches!(kind, "definition" | "assignment" | "return") || r.owner != name {
            continue;
        }
        let text = &r.span.text;
        if text.contains(['"', '\'']) || text.contains("/*") || text.contains("//") {
            continue;
        }
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            let Some(token) = word.strip_prefix("TYPE_").or_else(|| {
                // Unqualified short identifiers are variable names too.
                // Only a genuinely typed constructor or enum supports the role.
                (word.len() > 3 && text.contains(&format!("{word}::"))).then_some(word)
            }) else {
                continue;
            };
            if let Some(t) = type_key(token) {
                if tag.replace(t).is_some_and(|old| old != t) {
                    return false;
                }
            }
            if word
                .strip_prefix("TYPE_")
                .is_some_and(|w| w.eq_ignore_ascii_case(wanted))
            {
                descriptor = true;
            }
        }
    }
    if let Some(t) = tag {
        return type_key(wanted) == Some(t);
    }
    descriptor && type_key(wanted).is_none()
}

fn context_only(role: &Role) -> bool {
    matches!(
        role.kind.as_str(),
        "selector-domain" | "control-input" | "receiver"
    )
}
fn binary_operands(p: &Point) -> bool {
    p.operands.len() >= 2
        && p.operands[..2].iter().all(|op| !context_only(op))
        && p.operands[2..].iter().all(context_only)
}
fn edge(a: &Role, b: &Role, j: usize, s: &Slice) -> Option<Edge> {
    if context_only(b) {
        return None;
    }
    if known(&a.unit) && known(&b.unit) && a.unit != b.unit {
        // Comparing an index against the count is common. That does not
        // make the two *roles* interchangeable.
        return None;
    }
    if a.kind == "type" && !type_operand(a, b, j, s) {
        return None;
    }
    // A receiver or measured value cannot be replaced by an unrelated
    // argument merely to fill the last unassigned slot of the graph.
    if matches!(
        a.kind.as_str(),
        "index" | "declared" | "actual" | "receiver" | "parameter" | "return" | "element"
    ) && a.kind != b.kind
        && !matches!(b.kind.as_str(), "value" | "field")
    {
        return None;
    }
    let x = numeric(&a.span.text);
    let y = numeric(&b.span.text);
    if x.zip(y).is_some_and(|(x, y)| x != y) {
        return None;
    }
    if a.kind == "argument" && b.kind == "parameter" {
        return None;
    }
    let parameter = evidence(s, j).any(|(kind, r)| {
        kind == "parameter" && r.span.text == a.span.text && r.span.text == b.span.text
    });
    let role = (a.kind == "limit"
        && b.kind == "declared"
        && a.unit == "count"
        && b.unit == "count"
        && evidence(s, j).any(|(k, r)| k == "parameter" && r.span.text == b.span.text))
        || a.kind == "type"
        || x.zip(y).is_some()
        || parameter
        || (x.is_none()
            && a.kind == b.kind
            && !matches!(a.kind.as_str(), "value" | "constant" | "field" | "type"));
    let spelling = !a.span.text.is_empty() && a.span.text == b.span.text;
    Some(Edge {
        j,
        role,
        source: source_bound(s, j) || y.is_some(),
        spelling,
    })
}

type Quality = (usize, usize, usize);
#[derive(Default)]
struct Search {
    attempts: usize,
    truncated: bool,
    tied: bool,
    best: Option<(Quality, Vec<(usize, usize)>)>,
}
impl Search {
    fn visit(&mut self, graph: &[(usize, Vec<Edge>)], path: &mut Vec<(usize, usize)>, q: Quality) {
        let Some((i, options)) = graph.get(path.len()) else {
            match &self.best {
                Some((best, _)) if q.0 == best.0 && q.1 == best.1 => {
                    self.tied = true;
                    if q.2 > best.2 {
                        self.best = Some((q, path.clone()))
                    }
                }
                Some((best, _)) if *best > q => {}
                _ => {
                    self.best = Some((q, path.clone()));
                    self.tied = false
                }
            }
            return;
        };
        for edge in options {
            if path.iter().any(|(_, j)| *j == edge.j) {
                continue;
            }
            if self.attempts >= MAX_ASSIGNMENTS {
                self.truncated = true;
                return;
            }
            self.attempts += 1;
            path.push((*i, edge.j));
            self.visit(
                graph,
                path,
                (
                    q.0 + usize::from(edge.role && edge.source),
                    q.1 + usize::from(edge.role),
                    q.2 + usize::from(edge.spelling),
                ),
            );
            path.pop();
            if self.truncated {
                return;
            }
        }
    }
}

// An exact finite quotient of a comparison of two *already evaluated*
// mathematical integers. Do not use for NaN, overloads or casts. Values are
// witnesses in the local domain, not claims that a program entry reaches them.
fn order_mask(op: &str) -> Option<u8> {
    Some(match op {
        "<" => 1,
        "==" => 2,
        "<=" => 3,
        ">" => 4,
        "!=" => 5,
        ">=" => 6,
        _ => return None,
    })
}
fn swapped(mask: u8) -> u8 {
    (mask & 1) << 2 | (mask & 2) | (mask & 4) >> 2
}
fn type_key(s: &str) -> Option<(bool, u8)> {
    let token = s.trim().to_ascii_lowercase();
    let token = token.trim_start_matches("std::").trim_end_matches("_t");
    let signed = token.starts_with('i');
    let width = token
        .strip_prefix("uint")
        .or_else(|| token.strip_prefix("int"))
        .or_else(|| token.strip_prefix(['i', 'u']))?
        .parse()
        .ok()?;
    matches!(width, 8 | 16 | 32 | 64 | 128).then_some((signed, width))
}
fn int_type(s: &Slice, p: &Point, j: usize) -> Option<(bool, u8)> {
    let b = &p.operands[j];
    if !b
        .span
        .text
        .trim()
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return None;
    }
    let mut types = evidence(s, j)
        .filter(|(k, r)| *k == "type" && r.owner == b.span.text)
        .map(|(_, a)| type_key(&a.span.text));
    let ty = types.next()??;
    types.all(|t| t == Some(ty)).then_some(ty)
}
fn bound_domain(s: &Slice, p: &Point) -> Option<u8> {
    let lhs = int_type(s, p, 0);
    let rhs = int_type(s, p, 1);
    if lhs.is_some() && lhs == rhs {
        return (p.operands[0].span.text != p.operands[1].span.text).then_some(7);
    }
    let ((signed, width), v, reverse) = match (lhs, rhs) {
        (Some(t), None) => (t, numeric(&p.operands[1].span.text)?, false),
        (None, Some(t)) => (t, numeric(&p.operands[0].span.text)?, true),
        _ => return None,
    };
    if width == 128 {
        return None;
    }
    let (lo, hi) = if signed {
        (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
    } else {
        (0, (1i128 << width) - 1)
    };
    if !(lo..=hi).contains(&v) {
        return None;
    }
    let domain = 2 | u8::from(lo < v) | u8::from(v < hi) << 2;
    Some(if reverse { swapped(domain) } else { domain })
}
fn gap(pair: &mut Pair, reason: &str) {
    if !pair.gaps.iter().any(|m| m == reason) {
        pair.gaps.push(reason.into());
    }
}
fn same_object(d: &Duty, p: &Point, s: &Slice) -> bool {
    // Require a source-backed subject at an operand, never just a declaration
    // name, diagnostic tag, or comment. A projection through an unproven alias
    // remains open even if the spelling of a field matches.
    if !known(&d.subject) {
        return false;
    }
    (0..p.operands.len()).any(|j| {
        evidence(s, j).any(|(kind, src)| {
            matches!(kind, "type" | "parameter")
                && src.span.text.trim() == d.subject
                && (src.owner == p.operands[j].span.text
                    || src.owner == p.operands[j].owner && !src.owner.is_empty())
        })
    })
}
fn order_check(d: &Duty, p: &Point, s: &Slice, slots: &[usize], pair: &mut Pair) {
    if slots.len() != 2 || !binary_operands(p) || pair.mapping.len() != 2 {
        gap(pair, "predicate_arity_unknown");
        return;
    }
    let (Some(mut required), Some(mut actual)) = (order_mask(&d.op), order_mask(&p.op)) else {
        gap(pair, "unsupported_predicate");
        return;
    };
    let violation = d.roles.iter().any(|r| r.kind == "violation");
    if violation {
        required ^= 7;
        pair.reasons.push("explicit_violation".into())
    }
    if !p.truth {
        actual ^= 7;
        pair.reasons.push("false_edge".into())
    }
    let reverse = pair.mapping.contains(&(slots[0], 1));
    if reverse {
        actual = swapped(actual);
        pair.reasons.push("exchanged_operands".into())
    }
    if required == actual {
        pair.reasons.push("matching_comparison_shape".into())
    } else {
        gap(pair, "predicate_direction_differs")
    }
    if required == actual
        && !pair.gaps.iter().any(|g| {
            matches!(
                g.as_str(),
                "operand_source_unknown"
                    | "operand_role_unknown"
                    | "stage_mismatch"
                    | "result_not_bound"
            )
        })
    {
        pair.reasons.push("local_predicate_shape".into());
        pair.score += 1024;
    }
    // For distinct source-backed counts we can still evaluate the abstract
    // comparison over non-negative *mathematical* values. This deliberately
    // does not establish aliasing, cast safety, program reachability or a
    // delivered diagnostic, and never clears a failed verification premise.
    if slots.iter().all(|&i| d.roles[i].unit == "count")
        && p.operands[..2].iter().all(|r| r.unit == "count")
        && p.operands[0].owner != p.operands[1].owner
        && (0..2).all(|i| source_bound(s, i))
        && !pair.gaps.iter().any(|g| g == "operand_role_unknown")
    {
        let mut matrix = Vec::new();
        for x in 0..=2 {
            for y in 0..=2 {
                let bit = match x.cmp(&y) {
                    std::cmp::Ordering::Less => 1,
                    std::cmp::Ordering::Equal => 2,
                    std::cmp::Ordering::Greater => 4,
                };
                matrix.push(format!(
                    "{x},{y}={}/{}",
                    u8::from(required & bit != 0),
                    u8::from(actual & bit != 0)
                ));
            }
        }
        pair.reasons
            .push(format!("abstract_counts:clause/edge:{}", matrix.join(";")));
        if p.operands
            .iter()
            .any(|r| r.span.text.contains("cast<") || r.span.text.contains(" as "))
        {
            gap(pair, "count_conversion_must_preserve_value");
        }
    }
    let Some(domain) = bound_domain(s, p) else {
        gap(pair, "ordered_integer_domain_unknown");
        return;
    };
    let domain = if reverse { swapped(domain) } else { domain };
    if required & actual & domain == 0 {
        gap(pair, "no_joint_trigger")
    }
    for (bit, order) in [(1, "lt"), (2, "eq"), (4, "gt")] {
        if domain & bit == 0 {
            continue;
        }
        if required & bit != actual & bit {
            let diff = if required & bit != 0 {
                "clause_only"
            } else {
                "branch_only"
            };
            pair.counter
                .push(format!("conditional_order:{order}:{diff}"));
        }
    }
    pair.reasons.push(format!(
        "local_domain:{domain}:clause:{required}:branch:{actual}"
    ));
}

// Explicit, pure boolean fragments only. Parse the complete condition, never
// an arbitrarily extracted sub-string. Unsupported text or effects stay open.
#[derive(Debug)]
enum Flag {
    Atom(usize),
    Not(Box<Flag>),
    And(Box<Flag>, Box<Flag>),
    Or(Box<Flag>, Box<Flag>),
}
impl Flag {
    fn holds(&self, mask: usize) -> bool {
        match self {
            Self::Atom(i) => mask & (1 << i) != 0,
            Self::Not(f) => !f.holds(mask),
            Self::And(a, b) => a.holds(mask) && b.holds(mask),
            Self::Or(a, b) => a.holds(mask) || b.holds(mask),
        }
    }
}
fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn explicit_condition(text: &str, except: bool) -> Option<&str> {
    let t = text.trim();
    let prefixes: &[&str] = if except {
        &["except ", "unless ", "除非", "除去"]
    } else {
        &["if ", "when ", "If ", "When ", "如果", "若"]
    };
    let body = prefixes
        .iter()
        .find_map(|prefix| t.strip_prefix(prefix))?
        .trim();
    Some(
        body.strip_prefix('`')
            .and_then(|s| s.strip_suffix('`'))
            .unwrap_or(body)
            .trim(),
    )
}

fn flag_expr(s: &str, names: &mut Vec<String>, depth: usize) -> Option<Flag> {
    let s = s.trim();
    if depth > 16 || s.len() > 512 || s.is_empty() || !s.is_ascii() {
        return None;
    }
    for or in [true, false] {
        let mut level = 0u16;
        for (i, c) in s.bytes().enumerate() {
            match c {
                b'(' => level += 1,
                b')' => level = level.checked_sub(1)?,
                b'|' | b'&' if level == 0 && s[i..].starts_with(if or { "||" } else { "&&" }) => {
                    let left = Box::new(flag_expr(&s[..i], names, depth + 1)?);
                    let right = Box::new(flag_expr(&s[i + 2..], names, depth + 1)?);
                    return Some(if or {
                        Flag::Or(left, right)
                    } else {
                        Flag::And(left, right)
                    });
                }
                _ => {}
            }
        }
        if level != 0 {
            return None;
        }
    }
    if let Some(child) = s.strip_prefix('!') {
        return Some(Flag::Not(Box::new(flag_expr(child, names, depth + 1)?)));
    }
    if let Some(inner) = s.strip_prefix('(').and_then(|z| z.strip_suffix(')')) {
        return flag_expr(inner, names, depth + 1);
    }
    if !identifier(s) || matches!(s, "true" | "false" | "null" | "nullptr") {
        return None;
    }
    let index = names.iter().position(|n| n == s).unwrap_or_else(|| {
        names.push(s.into());
        names.len() - 1
    });
    Some(Flag::Atom(index))
}

fn guard_region(p: &Point) -> &Span {
    p.controls
        .iter()
        .filter(|c| c.start <= p.guard.start && c.end >= p.guard.end)
        .max_by_key(|c| c.end)
        .unwrap_or(&p.guard)
}

// Compare *conditional trigger sets* over a common local domain. Unknown
// reachability, exception binding and input availability remain independent.
fn finite_pair(
    pair: &mut Pair,
    values: usize,
    expected: impl Fn(usize) -> bool,
    actual: impl Fn(usize) -> bool,
    label: impl Fn(usize) -> String,
) {
    if values > 4096 {
        gap(pair, "finite_domain_budget");
        return;
    }
    let (mut required, mut extra, mut overlap) = (None, None, false);
    for v in 0..values {
        match (expected(v), actual(v)) {
            (true, true) => overlap = true,
            (true, false) if required.is_none() => required = Some(label(v)),
            (false, true) if extra.is_none() => extra = Some(label(v)),
            _ => {}
        }
    }
    if !overlap {
        gap(pair, "no_joint_trigger")
    }
    if let Some(v) = required {
        gap(pair, "conditional_uncovered_case");
        pair.counter.push(format!("conditional:clause_only:{v}"))
    }
    if let Some(v) = extra {
        gap(pair, "conditional_extra_case");
        pair.counter.push(format!("conditional:branch_only:{v}"))
    }
    pair.reasons.push(format!("finite_inputs:{values}"));
}

fn flag_check(d: &Duty, p: &Point, s: &Slice, pair: &mut Pair) -> Option<()> {
    if !matches!(d.op.as_str(), "bool" | "!")
        || !matches!(p.op.as_str(), "bool" | "!")
        || d.conditions.len() != 1
        || d.exceptions.len() > 1
        || d.roles.iter().any(|r| r.kind == "violation")
    {
        return None;
    }
    let mut names = vec![];
    let required = flag_expr(
        explicit_condition(&d.conditions[0].text, false)?,
        &mut names,
        0,
    )?;
    let exception = if let Some(ex) = d.exceptions.first() {
        Some(flag_expr(
            explicit_condition(&ex.text, true)?,
            &mut names,
            0,
        )?)
    } else {
        None
    };
    let observed = flag_expr(&guard_region(p).text, &mut names, 0)?;
    if names.len() > 12 {
        gap(pair, "finite_domain_budget");
        return Some(());
    }
    if names.iter().any(|name| {
        !p.operands.iter().enumerate().any(|(j, op)| {
            op.span.text == *name
                && evidence(s, j).any(|(k, r)| k == "parameter" && r.span.text == *name)
                && evidence(s, j).any(|(k, r)| {
                    k == "type" && r.owner == *name && matches!(r.span.text.trim(), "bool" | "Bool")
                })
        })
    }) {
        gap(pair, "boolean_binding_unproven")
    }
    let before = pair.gaps.len();
    finite_pair(
        pair,
        1 << names.len(),
        |mask| required.holds(mask) && !exception.as_ref().is_some_and(|ex| ex.holds(mask)),
        |mask| observed.holds(mask) == p.truth,
        |mask| {
            names
                .iter()
                .enumerate()
                .map(|(i, n)| format!("{n}={}", mask & (1 << i) != 0))
                .collect::<Vec<_>>()
                .join(",")
        },
    );
    if before == pair.gaps.len() {
        pair.reasons.push("matching_boolean_trigger_shape".into())
    }
    Some(())
}

// Recognize a finite set stated by qualified tag names. Always include an
// outside class: seeing several members does not establish a closed enum.
fn enum_check(d: &Duty, p: &Point, pair: &mut Pair) -> Option<()> {
    if d.op != "in"
        || d.conditions.len() != 1
        || !d.exceptions.is_empty()
        || d.roles.iter().any(|r| r.kind == "violation")
    {
        return None;
    }
    let clause = explicit_condition(&d.conditions[0].text, false)?;
    let (name, members) = clause
        .split_once(" in ")
        .or_else(|| clause.split_once("属于"))?;
    let name = name.trim();
    if !identifier(name) || members.len() > 1024 {
        return None;
    }
    let tags = members
        .trim()
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>();
    let tag = |s: &str| s.contains("::") && s.split("::").all(identifier);
    if !tags.iter().all(|s| tag(s)) {
        return None;
    }
    let region = guard_region(p).text.as_str();
    if region.len() > 2048 {
        return None;
    }
    let actual = region
        .split("||")
        .map(|atom| {
            let (lhs, rhs) = atom.split_once("==")?;
            (lhs.trim() == name && tag(rhs.trim())).then_some(rhs.trim())
        })
        .collect::<Option<Vec<_>>>()?;
    let mut domain = tags.clone();
    domain.extend(actual.iter().copied());
    domain.sort_unstable();
    domain.dedup();
    domain.push("<other>");
    finite_pair(
        pair,
        domain.len(),
        |i| tags.contains(&domain[i]),
        |i| actual.contains(&domain[i]) == p.truth,
        |i| format!("{name}={}", domain[i]),
    );
    gap(pair, "enum_identity_and_aliases_unproven");
    pair.reasons.push("qualified_category_set".into());
    Some(())
}

pub fn verify(d: &Duty, p: &Point, s: &Slice) -> Pair {
    if let Some(local) =
        predicate::guarded_slot(d, p, s).or_else(|| predicate::count_guard(d, p, s))
    {
        return local;
    }
    let mut result = Pair {
        status: "candidate".into(),
        ..Default::default()
    };
    let slots = slots(d);
    let stage = d.stage == p.stage
        || (d.stage == "compile"
            && matches!(
                p.stage.as_str(),
                "parse" | "typecheck" | "analysis" | "generation"
            ));
    if known(&d.stage) && known(&p.stage) && !stage {
        gap(&mut result, "stage_mismatch")
    } else if !known(&d.stage) || !known(&p.stage) {
        gap(&mut result, "stage_unknown")
    } else {
        result.reasons.push("stage_match".into())
    }
    if d.outcome == "diagnostic" && p.outcome == "diagnostic-build" {
        gap(&mut result, "diagnostic_commit_unknown")
    } else if !known(&d.outcome) || !known(&p.outcome) || d.outcome != p.outcome {
        gap(&mut result, "result_not_bound")
    } else if p.outcome == "return" {
        gap(&mut result, "caller_interpretation_unknown")
    } else {
        result.reasons.push("same_result_kind".into())
    }
    if p.outcome == "assertion" && matches!(d.outcome.as_str(), "diagnostic" | "throw") {
        result.status = "rejected".into();
        result
            .counter
            .push("internal_assertion_is_not_program_diagnostic".into())
    }
    if !same_object(d, p, s) {
        gap(&mut result, "concept_binding_unknown")
    }
    if d.roles.iter().any(|r| {
        r.kind == "negation"
            && !d.roles.iter().any(|op| {
                op.kind == "operator" && op.span.start <= r.span.start && op.span.end >= r.span.end
            })
    }) {
        gap(&mut result, "negation_scope_unknown")
    }
    if !d.exceptions.is_empty() {
        gap(&mut result, "exception_scope_unverified")
    }
    if !d.conditions.is_empty() {
        gap(&mut result, "antecedent_unverified")
    }
    if d.roles.iter().any(|r| {
        matches!(
            r.kind.as_str(),
            "disjunction" | "conjunction" | "quantifier"
        )
    }) {
        gap(&mut result, "compound_scope_unverified")
    }
    if d.modality != "must" && d.modality != "assert" {
        gap(&mut result, "modality_not_comparable")
    }
    if p.effect.start >= p.effect.end || p.guard.start >= p.guard.end || p.decl.start >= p.decl.end
    {
        gap(&mut result, "source_location_unknown")
    }
    if s.calls.iter().any(|c| !c.confirmed) {
        gap(&mut result, "open_call")
    }
    if !p.controls.is_empty() || !s.controls.is_empty() {
        gap(&mut result, "additional_control_conditions")
    }
    if !s.unknown.is_empty() || !p.unknown.is_empty() || !d.unknown.is_empty() {
        gap(&mut result, "upstream_unknown")
    }
    if !d.conditions.is_empty() {
        flag_check(d, p, s, &mut result);
        enum_check(d, p, &mut result);
    }
    if slots.is_empty() || p.operands.is_empty() {
        gap(&mut result, "missing_operands");
        if result.status != "rejected" {
            result.status = "unknown".into()
        }
        return result;
    }
    if slots.len() > MAX_ASSIGNMENTS || p.operands.len() > MAX_ASSIGNMENTS {
        gap(&mut result, "mapping_budget");
        return result;
    }
    let mut graph = slots
        .iter()
        .map(|&i| {
            let mut edges = p
                .operands
                .iter()
                .enumerate()
                .filter_map(|(j, b)| edge(&d.roles[i], b, j, s))
                .collect::<Vec<_>>();
            edges.sort_by_key(|e| Reverse((e.source && e.role, e.role, e.spelling)));
            (i, edges)
        })
        .collect::<Vec<_>>();
    graph.sort_by_key(|(i, e)| (e.len(), *i));
    let mut search = Search::default();
    search.visit(&graph, &mut Vec::new(), (0, 0, 0));
    result.attempts = search.attempts;
    if search.truncated {
        gap(&mut result, "mapping_budget")
    }
    if search.tied {
        gap(&mut result, "ambiguous_operand_mapping")
    }
    let Some(((bound, matched, lex), mut mapping)) = search.best else {
        gap(&mut result, "no_complete_mapping");
        if !search.truncated
            && graph.iter().any(|(i, edges)| {
                edges.is_empty()
                    && numeric(&d.roles[*i].span.text).is_some()
                    && p.operands.iter().all(|b| numeric(&b.span.text).is_some())
            })
        {
            result.status = "rejected".into();
            result.counter.push("distinct_integer_constants".into())
        }
        return result;
    };
    result.score = (bound * 1024 + matched * 32 + lex) as i64;
    if bound < slots.len() {
        gap(&mut result, "operand_source_unknown")
    }
    if bound > 0 {
        result.reasons.push(format!("sourced_roles:{bound}"))
    }
    for &(i, j) in &mapping {
        let a = &d.roles[i];
        let b = &p.operands[j];
        if known(&a.unit) && !known(&b.unit) && numeric(&b.span.text).is_none() {
            gap(&mut result, "unit_unknown")
        }
        if evidence(s, j).any(|(k, _)| k == "field") {
            gap(&mut result, "owner_alias_unproven")
        }
        if numeric(&b.span.text).is_none()
            && !evidence(s, j).any(|(k, r)| {
                k == "parameter" && r.span.text == a.span.text && r.span.text == b.span.text
            })
        {
            gap(&mut result, "operand_identity_unproven")
        }
    }
    if matched < slots.len() {
        gap(&mut result, "operand_role_unknown")
    }
    if search.tied || search.truncated {
        // Keep the proposal and gaps for investigation, but no arbitrary
        // winner may be consumed as an operand correspondence downstream.
        result.score = 0;
        return result;
    }
    mapping.sort_unstable();
    result.mapping = mapping;
    order_check(d, p, s, &slots, &mut result);
    if result.gaps.is_empty() && result.status != "rejected" {
        result.status = "local_support".into();
        result.reasons.push("on_reaching_branch_only".into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(text: &str) -> Span {
        span(text, 0, text.len())
    }
    fn role(kind: &str, text: &str) -> Role {
        Role {
            kind: kind.into(),
            span: at(text),
            owner: text.into(),
            unit: String::new(),
        }
    }
    fn sample() -> (Duty, Point, Slice) {
        let roles = vec![role("index", "offset"), role("limit", "upper")];
        let d = Duty {
            subject: "offset".into(),
            action: "compare".into(),
            roles: roles.clone(),
            op: ">=".into(),
            stage: "analysis".into(),
            outcome: "diagnostic".into(),
            modality: "assert".into(),
            span: at("offset >= upper gives an error"),
            ..Duty::default()
        };
        let p = Point {
            decl: at("void check(uint32_t offset, uint32_t upper)"),
            guard: at("offset >= upper"),
            op: ">=".into(),
            truth: true,
            operands: roles,
            stage: "analysis".into(),
            effect: at("report(error)"),
            outcome: "diagnostic".into(),
            ..Point::default()
        };
        let mut s = Slice::default();
        for (j, name) in ["offset", "upper"].iter().enumerate() {
            s.sources.push(role(&format!("parameter:{j}"), name));
            s.sources.push(Role {
                owner: name.to_string(),
                ..role(&format!("type:{j}"), "uint32_t")
            });
        }
        (d, p, s)
    }
    #[test]
    fn search_features_are_not_proof() {
        let terms = keys("maxHTTPBytes(FixedNode); 运行时下标");
        for w in ["http", "bytes", "fixed", "runtime", "index"] {
            assert!(terms.iter().any(|x| x == w))
        }
        let (d, p, _) = sample();
        let a = verify(&d, &p, &Slice::default());
        assert_ne!(a.status, "local_support");
        assert!(a.gaps.contains(&"operand_source_unknown".into()));
    }
    #[test]
    fn every_integer_comparison_reverses_on_swap_and_complements_on_false() {
        for (op, exchanged, negated) in [
            ("<", ">", ">="),
            ("<=", ">=", ">"),
            ("==", "==", "!="),
            ("!=", "!=", "=="),
            (">", "<", "<="),
            (">=", "<=", "<"),
        ] {
            let (mut d, mut p, mut s) = sample();
            d.op = op.into();
            p.truth = false;
            p.op = negated.into();
            p.guard = at(&format!("offset {negated} upper"));
            assert_eq!(verify(&d, &p, &s).status, "local_support");
            p.truth = true;
            p.op = exchanged.into();
            p.guard = at(&format!("upper {exchanged} offset"));
            p.operands.reverse();
            for r in &mut s.sources {
                let (kind, id) = r.kind.split_once(':').unwrap();
                r.kind = format!("{kind}:{}", usize::from(id == "0"));
            }
            let a = verify(&d, &p, &s);
            assert_eq!(a.status, "local_support");
            assert_eq!(a.mapping, vec![(0, 1), (1, 0)]);
            p.truth = false;
            let a = verify(&d, &p, &s);
            assert_ne!(a.status, "local_support");
            assert_eq!(a.counter.len(), 3);
        }
    }
    #[test]
    fn unknown_domains_exceptions_and_wrong_owner_do_not_promote() {
        let (mut d, p, mut s) = sample();
        d.exceptions.push(at("unless privileged"));
        assert_ne!(verify(&d, &p, &s).status, "local_support");
        d.exceptions.clear();
        d.subject = "unrelated".into();
        assert_ne!(verify(&d, &p, &s).status, "local_support");
        d.subject = "offset".into();
        s.sources[1].span = at("double");
        assert!(
            verify(&d, &p, &s)
                .gaps
                .contains(&"ordered_integer_domain_unknown".into())
        );
    }
    #[test]
    fn violation_requires_explicit_consequence_and_actual_report() {
        let (mut d, mut p, s) = sample();
        d.op = "<".into();
        d.modality = "must".into();
        assert_ne!(verify(&d, &p, &s).status, "local_support");
        d.roles.push(role("violation", "otherwise error"));
        assert_eq!(verify(&d, &p, &s).status, "local_support");
        p.outcome = "diagnostic-build".into();
        assert_ne!(verify(&d, &p, &s).status, "local_support");
    }
    #[test]
    fn keep_unmapped_roles_and_budget_truncation() {
        let (mut d, mut p, _) = sample();
        d.roles = vec![role("declared", "expected"), role("actual", "observed")];
        p.operands = vec![
            role("actual", "parts.size()"),
            role("actual", "parts.size()"),
        ];
        let a = verify(&d, &p, &Slice::default());
        assert!(a.gaps.contains(&"no_complete_mapping".into()));
        p.operands = vec![role("field", "a"), role("field", "b")];
        let a = verify(&d, &p, &Slice::default());
        assert!(a.gaps.contains(&"ambiguous_operand_mapping".into()));
        p.operands = vec![role("value", "x"); 10];
        d.roles = (0..10).map(|i| role("value", &format!("x{i}"))).collect();
        let a = verify(&d, &p, &Slice::default());
        assert_eq!(a.attempts, 32);
        assert!(a.gaps.contains(&"mapping_budget".into()));
    }

    #[test]
    fn exception_modifies_the_antecedent_only() {
        let (mut d, mut p, s) = sample();
        d.op = "bool".into();
        p.op = "bool".into();
        d.conditions = vec![at("if (enabled || forced)")];
        d.exceptions = vec![at("unless paused")];
        p.guard = at("!paused && (forced || enabled)");
        let a = verify(&d, &p, &s);
        assert!(a.reasons.contains(&"finite_inputs:8".into()));
        assert!(a.reasons.contains(&"matching_boolean_trigger_shape".into()));
        assert_ne!(a.status, "local_support");
        p.guard = at("forced || enabled && !paused");
        let a = verify(&d, &p, &s);
        assert!(
            a.counter
                .iter()
                .any(|c| c.contains("paused=true") && c.contains("forced=true"))
        );
        p.guard = at("poll() && !paused");
        assert!(
            !verify(&d, &p, &s)
                .reasons
                .iter()
                .any(|r| r.starts_with("finite_inputs"))
        );
    }
    #[test]
    fn stop_before_truth_table_overflow() {
        let (mut d, mut p, s) = sample();
        d.op = "bool".into();
        p.op = "bool".into();
        let flags = (0..13)
            .map(|i| format!("flag{i}"))
            .collect::<Vec<_>>()
            .join("||");
        d.conditions = vec![at(&format!("if {flags}"))];
        p.guard = at(&flags);
        assert!(
            verify(&d, &p, &s)
                .gaps
                .contains(&"finite_domain_budget".into())
        )
    }
    #[test]
    fn distinct_unions_keep_possible_counterexamples() {
        let (mut d, mut p, s) = sample();
        d.op = "in".into();
        d.conditions = vec![at("if kind in {Color::Red, Color::Blue}")];
        p.guard = at("kind == Color::Blue || kind == Color::Pink");
        let a = verify(&d, &p, &s);
        assert!(
            a.counter
                .iter()
                .any(|c| c.contains("clause_only:kind=Color::Red"))
        );
        assert!(
            a.counter
                .iter()
                .any(|c| c.contains("branch_only:kind=Color::Pink"))
        );
        let replay = audit(&d, &p, &s, &a);
        assert_eq!(replay["comparison"]["cells"], 4);
        assert_eq!(replay["comparison"]["edge_implies_clause"], false);
        assert_eq!(replay["comparison"]["clause_implies_edge"], false);
        assert_ne!(a.status, "local_support")
    }

    #[test]
    fn count_matrix_cannot_prove_conversions_or_a_delivered_diagnostic() {
        let (mut d, mut p, mut s) = sample();
        d.op = "==".into();
        d.modality = "must".into();
        d.roles = vec![
            role("declared", "expected"),
            role("actual", "given"),
            role("violation", "otherwise error"),
        ];
        p.op = "!=".into();
        p.guard = at("rule.length != static_cast<int32_t>(items.size())");
        p.operands = vec![
            role("declared", "rule.length"),
            role("actual", "static_cast<int32_t>(items.size())"),
        ];
        for r in d.roles[..2].iter_mut().chain(&mut p.operands) {
            r.unit = "count".into()
        }
        p.outcome = "diagnostic-build".into();
        s.sources = vec![role("definition:0", "rule"), role("parameter:1", "items")];
        let a = verify(&d, &p, &s);
        assert!(
            a.reasons
                .iter()
                .any(|r| r.contains("0,0=0/0;0,1=1/1") && r.contains("2,2=0/0"))
        );
        assert!(
            a.gaps
                .contains(&"count_conversion_must_preserve_value".into())
        );
        assert!(a.gaps.contains(&"diagnostic_commit_unknown".into()));
        let domain = &audit(&d, &p, &s, &a)["comparison"]["domain"];
        assert_eq!(domain["kind"], "abstract_count_order");
        assert_eq!(domain["common_preserving_max"], "2147483647");
        assert_eq!(domain["source_domain_proven"], false);
        assert_ne!(a.status, "local_support")
    }

    #[test]
    fn descriptor_must_have_matching_source_not_arbitrary_context() {
        let (mut d, mut p, mut s) = sample();
        d.op = "is".into();
        d.roles = vec![role("index", "offset"), role("type", "UInt16")];
        p.guard = at("!validate(state, expected, offset)");
        p.op = "!".into();
        p.operands = vec![
            role("value", "state"),
            role("value", "expected"),
            role("index", "offset"),
        ];
        s.sources = vec![
            role("parameter:0", "state"),
            Role {
                owner: "state".into(),
                ..role("type:0", "ParseState&")
            },
            role("parameter:2", "offset"),
        ];
        assert!(verify(&d, &p, &s).mapping.is_empty());
        s.sources.push(Role {
            owner: "expected".into(),
            ..role("definition:1", "{make(Tag::TYPE_UINT16)}")
        });
        assert_eq!(verify(&d, &p, &s).mapping, vec![(0, 2), (1, 1)]);
        let mut misleading = p.clone();
        misleading.operands[1].span = at("i8");
        let mut renamed = s.clone();
        renamed.sources.last_mut().unwrap().owner = "i8".into();
        assert_eq!(
            verify(&d, &misleading, &renamed).mapping,
            vec![(0, 2), (1, 1)]
        );
        s.sources.last_mut().unwrap().span = at("{make(Tag::TYPE_INT16)}");
        assert!(verify(&d, &p, &s).mapping.is_empty());
        s.sources.last_mut().unwrap().span = at("cond ? Tag::TYPE_INT8 : Tag::TYPE_UINT16");
        assert!(verify(&d, &p, &s).mapping.is_empty());
    }
    #[test]
    fn interval_both_directions_and_nonvacuity() {
        let (mut d, mut p, s) = sample();
        d.conditions = vec![at("when offset >= 8 && offset < 20")];
        d.exceptions = vec![at("unless offset == 10")];
        p.guard = at("offset > 8 && offset < 20");
        let a = verify(&d, &p, &s);
        let v = &audit(&d, &p, &s, &a)["comparison"];
        assert_eq!(v["clause_only"], serde_json::json!(["8", "8"]));
        assert_eq!(v["edge_only"], serde_json::json!(["10", "10"]));
        p.guard = at("offset < 0");
        let v = &audit(&d, &p, &s, &a)["comparison"];
        assert!(v["joint"].is_null());
        assert!(v["edge_implies_clause"].is_null());
        assert_ne!(a.status, "local_support");
    }
    #[test]
    fn count_cast_overflow_is_not_proved_by_samples() {
        let (d, mut p, s) = sample();
        p.operands[1].span = at("static_cast<int16_t>(upper)");
        let pair = verify(&d, &p, &s);
        let v = audit(&d, &p, &s, &pair);
        assert_eq!(v["conversions"][0]["all_source_values_fit"], false);
        assert_eq!(v["conversions"][0]["preserving_interval"][1], "32767");
        assert_eq!(v["establishes_implementation"], false);
    }
}

// Given a grounded local predicate, identify which *particular* call operand
// supplies its role. No callee search here: only exact source-bound slots
// indexed on the caller can instantiate the witness.
fn at(outer: &Span, inner: &Span) -> bool {
    outer.start <= inner.start
        && inner.start < inner.end
        && inner.end <= outer.end
        && outer.end - outer.start == outer.text.len()
        && outer
            .text
            .get(inner.start - outer.start..inner.end - outer.start)
            == Some(inner.text.as_str())
}
fn transfer(
    p: &Point,
    s: &Slice,
    callee: &File,
    q: &Point,
    t: &Slice,
    proof: &Pair,
) -> Option<(Vec<(usize, usize)>, String)> {
    transfer_frame(p, s, callee, q, t, proof, false)
}
fn transfer_frame(
    p: &Point,
    s: &Slice,
    callee: &File,
    q: &Point,
    t: &Slice,
    proof: &Pair,
    projection: bool,
) -> Option<(Vec<(usize, usize)>, String)> {
    if p.outcome != "call" || p.op != "projection" || !s.unknown.is_empty() || !t.unknown.is_empty()
    {
        return None;
    }
    // Assignment projections can have an upstream expression in guard.
    // In that case only the invocation producing this effect owns its arguments.
    let invocation = if p.effect.text.is_empty() {
        &p.guard
    } else {
        &p.effect
    };
    let mut calls = s.calls.iter().filter(|c| at(invocation, &c.site));
    let call = calls.next()?;
    if calls.next().is_some()
        || !call.confirmed
        || call.id.is_empty()
        || call.id.starts_with("navigation:")
        || proof
            .reasons
            .iter()
            .filter_map(|r| r.strip_prefix("caller_slot:"))
            .any(|id| id != call.id)
        || call.callee != *callee
        || !at(&q.decl, &call.definition)
    {
        return None;
    }
    let mut mapping = Vec::new();
    for &(slot, j) in &proof.mapping {
        let target = q.operands.get(j)?;
        let mut params =
            evidence(t, j).filter(|(k, r)| {
                *k == "parameter"
                    && at(&q.decl, &r.span)
                    && if projection {
                        let unit = format!("parameter:{}", r.span.start);
                        (t.sources.iter().any(|x| {
                            x.kind == "range-source" && x.span == r.span && x.unit == r.unit
                        }) && t.sources.iter().any(|x| {
                            x.kind == "range-element"
                                && x.owner == target.span.text
                                && x.unit == unit
                                && r.unit == format!("binding:{}", x.span.start)
                        })) || evidence(t, j).any(|(k, u)| {
                            k == "param-use"
                                && u.unit == unit
                                && evidence(t, j).any(|(kind, d)| {
                                    kind == "definition"
                                        && d.owner == u.owner
                                        && at(&d.span, &u.span)
                                        && t.sources.iter().any(|x| {
                                            x.kind == "static-template" && at(&d.span, &x.span)
                                        })
                                })
                        })
                    } else {
                        r.span.text == target.owner || r.span.text == target.span.text
                    }
            });
        let Some((_, param)) = params.next() else {
            continue;
        };
        if params.next().is_some() {
            return None;
        }
        let mut formals = s.sources.iter().filter(|r| {
            r.kind.starts_with("formal:")
                && r.owner.starts_with(&format!("{}@", call.id))
                && at(&r.span, &param.span)
                && at(&q.decl, &r.span)
        });
        let formal = formals.next()?;
        if formals.next().is_some() {
            return None;
        }
        let index = formal.kind.strip_prefix("formal:")?.parse::<usize>().ok()?;
        if formal.owner != format!("{}@{index}", call.id) {
            return None;
        }
        let actual = format!("argument:{index}");
        let mut args = s
            .sources
            .iter()
            .filter(|r| r.kind == actual && r.owner == formal.owner && at(invocation, &r.span));
        let arg = args.next()?;
        if args.next().is_some() {
            return None;
        }
        // If this local proof relies on one concrete caller, do not
        // instantiate it for a different caller with the same callee.
        if t.sources
            .iter()
            .any(|r| r.kind == "slot:return" && !at(&target.span, &r.span))
        {
            if !t.calls.iter().any(|c| c == call)
                || !t
                    .sources
                    .iter()
                    .any(|r| r.kind == "slot:return" && r.span == arg.span)
            {
                return None;
            }
        }
        let mut operands = p
            .operands
            .iter()
            .enumerate()
            .filter(|(_, r)| r.span == arg.span);
        let (i, _) = operands.next()?;
        if operands.next().is_some() || mapping.iter().any(|&(_, n)| n == i) {
            return None;
        }
        mapping.push((slot, i));
    }
    (!mapping.is_empty()).then(|| (mapping, format!("caller_slot:{}", call.id)))
}

// Control dependencies are not alternative implementations. A control can
// restrict a witnessed receiver only when the same formal declaration feeds
// the projection and the enclosing branch. Require a typed AST branch mark.
fn control_support(
    p: &Point,
    s: &Slice,
    q: &Point,
    t: &Slice,
    proof: &Pair,
) -> Option<(Vec<(usize, usize)>, String)> {
    if p.decl != q.decl
        || p.guard.end >= q.guard.start
        || !s.unknown.is_empty()
        || !t.unknown.is_empty()
    {
        return None;
    }
    for c in &q.controls {
        if !p.controls.contains(c) || !at(c, &p.guard) || !t.controls.contains(c) {
            continue;
        }
        let key = format!("continue-if-true:{}", c.start);
        if !t
            .sources
            .iter()
            .any(|r| r.kind == key && at(&q.guard, &r.span))
        {
            continue;
        }
        for &(slot, j) in &proof.mapping {
            let receiver = &q.operands.get(j)?.owner;
            for (_, arg) in evidence(t, j).filter(|(k, r)| {
                *k == "parameter" && &r.span.text == receiver && at(&q.decl, &r.span)
            }) {
                for (i, x) in p.operands.iter().enumerate() {
                    if at(&p.guard, &x.span)
                        && evidence(s, i).any(|(k, r)| k == "parameter" && r.span == arg.span)
                        && x.span
                            .text
                            .trim_start_matches(['*', '&'])
                            .strip_prefix(receiver)
                            .is_some_and(|tail| tail.starts_with('.') || tail.starts_with("->"))
                    {
                        return Some((vec![(slot, i)], format!("receiver_control:{}", c.start)));
                    }
                }
            }
        }
    }
    None
}

fn disjunct(
    p: &Point,
    s: &Slice,
    q: &Point,
    t: &Slice,
    proof: &Pair,
) -> Option<(Vec<(usize, usize)>, String)> {
    if !proof
        .reasons
        .iter()
        .any(|r| r == "signed_ir_comparison_to_true_successor")
        || !s.unknown.is_empty()
        || p.decl != q.decl
        || p.controls != q.controls
        || p.effect != q.effect
        || p.guard == q.guard
        || p.truth != q.truth
        || p.stage != q.stage
        || p.outcome != q.outcome
        || !s.sources.iter().any(|r| {
            r.kind == "static-callee"
                && at(&p.guard, &r.span)
                && r.span.text.starts_with("CreateICmp")
        })
    {
        return None;
    }
    let &(slot, j) = proof.mapping.first()?;
    let formal = evidence(t, j).find(|(k, _)| *k == "parameter")?.1;
    let i = p.operands.iter().enumerate().position(|(i, x)| {
        x.kind == "index"
            && x.span.text == formal.span.text
            && evidence(s, i).any(|(k, r)| k == "parameter" && r.span == formal.span)
    })?;
    Some((
        vec![(slot, i)],
        "additional_disjunct_implication_unchecked".into(),
    ))
}

// Follow an explicitly tested modifier through forwarding, rejection and
// selector sites. Only return complete traces to a diagnostic constructor.
// These traces witness checks reached through a modifier-bearing argument,
// not its necessity, applicability to every type, or diagnostic delivery.
fn modifier_paths<'a>(
    d: &Duty,
    points: &std::collections::BTreeMap<usize, (Point, Slice)>,
    pairs: &[(usize, Pair)],
    file: &impl Fn(usize) -> &'a File,
) -> std::collections::BTreeMap<usize, Pair> {
    use std::collections::{BTreeMap, VecDeque};
    let mut found = BTreeMap::new();
    if d.action != "argument"
        || d.modality != "must"
        || !d.unknown.is_empty()
        || !d.exceptions.is_empty()
    {
        return found;
    }
    let role = |name: &str| {
        let mut roles = d
            .roles
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == name && r.owner == d.subject && at(&d.span, &r.span));
        let v = roles.next()?;
        roles.next().is_none().then_some(v)
    };
    let (Some((slot, modifier)), Some((_, expression)), Some((_, argument))) =
        (role("modifier"), role("expression"), role("argument"))
    else {
        return found;
    };
    if !at(&expression.span, &modifier.span)
        || !identifier(&modifier.span.text)
        || argument.span.end > modifier.span.start
    {
        return found;
    }
    let mut pending = VecDeque::new();
    let mut eligible = Vec::new();
    for (i, r) in pairs {
        let (p, s) = &points[i];
        if !s.unknown.is_empty()
            || !p.truth
            || p.stage != "typecheck"
            || p.operands.len() != 1
            || !r.counter.is_empty()
            || r.status != "candidate"
        {
            continue;
        }
        let Projection { formal, field, .. } = match projection(p, s) {
            Some(v) => v,
            None => continue,
        };
        eligible.push(*i);
        let Some(field) = field else { continue };
        let Some((_, key)) = field
            .text
            .split_once("->")
            .or_else(|| field.text.split_once('.'))
        else {
            continue;
        };
        if p.op == "bool"
            && p.outcome == "return"
            && p.guard == *field
            && p.effect.text.starts_with("return ")
            && key.eq_ignore_ascii_case(&format!("with{}", modifier.span.text))
        {
            pending.push_back((vec![*i], vec![], formal.clone(), false, false));
        }
    }
    let mut visits = 0;
    while let Some((path, trail, formal, rejection, projected)) = pending.pop_front() {
        visits += 1;
        if visits > 128 {
            return BTreeMap::new();
        }
        let i = *path.last().unwrap();
        let (p, s) = &points[&i];
        let Some(origin) = projection(p, s) else {
            continue;
        };
        if origin.formal != &formal {
            continue;
        }
        if p.outcome == "diagnostic-build"
            && p.op == "!"
            && rejection
            && projected
            && origin.field.is_some_and(|v| at(&p.guard, v))
            && p.effect
                .text
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|x| x == formal.text)
            && evidence(s, 0).any(|(k, r)| {
                k == "definition" && r.owner == p.operands[0].owner && r.span.end < p.guard.start
            })
        {
            let mut reasons = vec![
                "modifier_argument_to_diagnostic_dependency".to_string(),
                "dependency_only_not_predicate_equivalence".into(),
                "requires_type_and_path_applicability".into(),
                format!("path:{path:?}"),
            ];
            reasons.extend(trail);
            for id in path {
                found.entry(id).or_insert_with(|| Pair {
                    mapping: vec![(slot, 0)],
                    status: "local_support".into(),
                    reasons: reasons.clone(),
                    attempts: 1,
                    ..Default::default()
                });
            }
            continue;
        }
        let reject = p.op == "!"
            && p.outcome == "return"
            && p.effect.text == "return false"
            && p.guard.text.starts_with('!');
        let selector = p.outcome == "branch"
            && p.effect.text.starts_with("case ")
            && p.effect.text.contains("return ");
        if !reject && !selector && !(p.outcome == "return" && p.effect.text.starts_with("return "))
        {
            continue;
        }
        let use_site = if reject { &p.guard } else { &p.effect };
        for call in s.calls.iter().filter(|c| {
            c.confirmed
                && !c.id.is_empty()
                && !c.id.starts_with("navigation:")
                && at(use_site, &c.site)
        }) {
            if s.calls.iter().filter(|e| e.site == call.site).count() != 1 {
                continue;
            }
            for actual in s.sources.iter().filter(|a| {
                a.kind.starts_with("argument:")
                    && a.owner.starts_with(&format!("{}@", call.id))
                    && at(use_site, &a.span)
            }) {
                let Some(ordinal) = actual
                    .kind
                    .strip_prefix("argument:")
                    .and_then(|n| n.parse::<usize>().ok())
                else {
                    continue;
                };
                if actual.owner != format!("{}@{ordinal}", call.id) {
                    continue;
                }
                let proj = selector
                    && s.sources.iter().any(|f| {
                        f.kind == "static-projection"
                            && at(&p.guard, &f.span)
                            && f.span.text.starts_with(&format!("{}.", formal.text))
                            && f.span.text != p.guard.text
                            && actual.span.text.contains(&format!("({}.", f.span.text))
                    });
                if actual.span.text != formal.text && !proj {
                    continue;
                }
                let mut targets = s
                    .sources
                    .iter()
                    .filter(|v| v.kind.starts_with("formal:") && v.owner == actual.owner);
                let Some(target) = targets.next() else {
                    continue;
                };
                if targets.next().is_some() || target.kind != format!("formal:{ordinal}") {
                    continue;
                }
                for &j in &eligible {
                    let (q, t) = &points[&j];
                    if call.callee != *file(j)
                        || !at(&q.decl, &call.definition)
                        || !at(&q.decl, &target.span)
                        || !t.calls.contains(call)
                        || path.contains(&j)
                    {
                        continue;
                    }
                    let Some(next) = projection(q, t) else {
                        continue;
                    };
                    if !at(&target.span, next.formal) {
                        continue;
                    }
                    let mut trace = path.clone();
                    trace.push(j);
                    let mut links = trail.clone();
                    links.push(format!("call_slot:{}", actual.owner));
                    pending.push_back((
                        trace,
                        links,
                        next.formal.clone(),
                        rejection || reject,
                        projected || proj,
                    ));
                }
            }
        }
    }
    found
}
struct Projection<'a> {
    formal: &'a Span,
    field: Option<&'a Span>,
}
fn projection<'a>(p: &Point, s: &'a Slice) -> Option<Projection<'a>> {
    let mut inputs = evidence(s, 0).filter(|(k, r)| *k == "parameter" && at(&p.decl, &r.span));
    let (_, param) = inputs.next()?;
    if inputs.next().is_some() {
        return None;
    }
    Some(Projection {
        formal: &param.span,
        field: s
            .sources
            .iter()
            .find(|r| r.kind == "static-projection" && r.span == p.operands[0].span)
            .map(|v| &v.span),
    })
}

pub(super) fn propagate<'a>(
    d: &Duty,
    points: &std::collections::BTreeMap<usize, (Point, Slice)>,
    pairs: &mut [(usize, Pair)],
    file: impl Fn(usize) -> &'a File,
) -> std::collections::BTreeMap<usize, Pair> {
    let mut predicates = std::collections::BTreeMap::new();
    let mut paths = modifier_paths(d, points, pairs, &file);
    for (i, row) in pairs.iter_mut() {
        if let Some(mut proof) = paths.remove(i) {
            proof.channels = row.channels.clone();
            predicates.insert(*i, std::mem::replace(row, proof));
        }
    }
    if d.action == "index" && d.stage == "runtime" && d.outcome == "throw" && !d.subject.is_empty()
    {
        let mut generated = Vec::new();
        for (id, row) in pairs.iter() {
            let (q, t) = &points[id];
            if row.status != "candidate" || !row.counter.is_empty() {
                continue;
            }
            let Some(mut proof) = predicate::emitted_index(d, q, t) else {
                continue;
            };
            // Identify one specific caller which passes the IR array
            // cardinality and a ranged element into those very slots.
            for (caller, _) in pairs.iter() {
                let (p, s) = &points[caller];
                if p.op != "projection"
                    || p.stage != "generation"
                    || !p.guard.text.starts_with("llvm::ConstantInt::get(")
                    || !t
                        .calls
                        .iter()
                        .any(|c| c.confirmed && at(&p.effect, &c.site) && s.calls.contains(c))
                {
                    continue;
                }
                let Some((m, id_call)) = transfer(p, s, file(*id), q, t, &proof) else {
                    continue;
                };
                if m.len() != 2 {
                    continue;
                }
                let index = &p.operands[m[0].1];
                let length = &p.operands[m[1].1];
                if !p.controls.iter().any(|c| {
                    c.text.split_once(':').is_some_and(|(lhs, _)| {
                        lhs.split_whitespace().last() == Some(index.span.text.as_str())
                    })
                }) || !evidence(s, m[1].1).any(|(k, r)| {
                    k == "definition" && r.span == p.guard && r.owner == length.span.text
                }) {
                    continue;
                }
                // LLVM ArrayType cardinality must come from the checked
                // array projection. A similarly named builder is inadequate.
                let Some(member) = s.sources.iter().find(|r| {
                    r.kind == "static-callee"
                        && r.span.text == "getNumElements"
                        && at(&p.guard, &r.span)
                }) else {
                    continue;
                };
                let Some(receiver) = p
                    .guard
                    .text
                    .get(..member.span.start - p.guard.start)
                    .and_then(|text| text.rsplit_once(','))
                    .and_then(|(_, arg)| arg.trim().strip_suffix("->"))
                else {
                    continue;
                };
                // A subject mention only selects the local IR context.
                // Neither this spelling nor an array representation proves
                // the source-language type or caller's applicability.
                let mentioned = receiver.eq_ignore_ascii_case(&d.subject)
                    || p.decl.text.match_indices(&d.subject).any(|(i, word)| {
                        let after = &p.decl.text[i + word.len()..];
                        (word.starts_with(char::is_uppercase)
                            || p.decl.text[..i].ends_with(|c: char| !c.is_alphanumeric()))
                            && !after.starts_with(char::is_lowercase)
                    });
                if !mentioned
                    || !identifier(receiver)
                    || !evidence(s, m[1].1).any(|(k, v)| {
                        k == "definition"
                            && v.owner == receiver
                            && v.span.end < p.guard.start
                            && s.sources.iter().any(|f| {
                                f.kind == "static-template"
                                    && f.span.text == "llvm::cast<llvm::ArrayType>"
                                    && at(&v.span, &f.span)
                            })
                    })
                {
                    continue;
                }
                if !s.sources.iter().any(|e| {
                    e.kind == "range-element"
                        && e.owner == index.span.text
                        && p.controls.iter().any(|c| at(c, &e.span))
                        && s.sources.iter().any(|source| {
                            source.kind == "range-source"
                                && at(&p.decl, &source.span)
                                && source.unit == format!("binding:{}", e.span.start)
                                && e.unit == format!("parameter:{}", source.span.start)
                        })
                }) {
                    continue;
                }
                proof.channels = row.channels.clone();
                proof.reasons.extend([
                    id_call,
                    format!("count_source:{caller}"),
                    "source_type_and_entry_applicability_not_proven".into(),
                ]);
                generated.push((*id, proof));
                break;
            }
        }
        for (id, proof) in generated {
            if let Some((_, row)) = pairs.iter_mut().find(|(i, _)| *i == id) {
                predicates.insert(id, std::mem::replace(row, proof));
            }
        }
    }
    // One-hop replay. Never feed projected supports back as roots: mutual
    // recursion without a concrete predicate cannot seed a proof.
    let roots: Vec<_> = pairs
        .iter()
        .filter(|(_, r)| {
            r.status == "local_support"
                && !r
                    .reasons
                    .iter()
                    .any(|x| x == "dependency_only_not_predicate_equivalence")
                && r.counter.is_empty()
                && r.gaps.is_empty()
                && !r.mapping.is_empty()
        })
        .cloned()
        .collect();
    if roots.is_empty() {
        return predicates;
    }
    for (i, r) in pairs.iter_mut() {
        if !matches!(r.status.as_str(), "candidate" | "unknown") || !r.counter.is_empty() {
            continue;
        }
        let (p, s) = &points[i];
        let mut witnesses = roots.iter().filter_map(|(j, proof)| {
            let (q, t) = &points[j];
            let (mapping, reason) = transfer(p, s, file(*j), q, t, proof).or_else(|| {
                (file(*i) == file(*j))
                    .then(|| {
                        control_support(p, s, q, t, proof).or_else(|| disjunct(p, s, q, t, proof))
                    })
                    .flatten()
            })?;
            Some((mapping, reason, *j))
        });
        let Some((mapping, reason, seed)) = witnesses.next() else {
            continue;
        };
        if witnesses.any(|(m, why, _)| m != mapping || why != reason) {
            continue;
        }
        // Retain the complete independent predicate assessment, including
        // all its unresolved prerequisites. The new witness proves only
        // data/control dependence, never the sender's predicate.
        let dependency = Pair {
            status: "local_support".into(),
            mapping,
            channels: r.channels.clone(),
            score: r.score,
            reasons: vec![
                reason,
                format!("grounded_predicate:{seed}"),
                "dependency_only_not_predicate_equivalence".into(),
            ],
            attempts: 1,
            ..Default::default()
        };
        predicates.insert(*i, std::mem::replace(r, dependency));
    }
    // Instantiate one more verified input frame only when the first
    // projection is itself the count/range witness of a grounded predicate.
    // Do not use derived callers as new roots, even in recursive components.
    let mut summaries = Vec::new();
    for (j, dep) in pairs.iter() {
        if dep.status != "local_support"
            || !dep
                .reasons
                .iter()
                .any(|r| r == "dependency_only_not_predicate_equivalence")
        {
            continue;
        }
        let Some(root) = dep
            .reasons
            .iter()
            .find_map(|r| r.strip_prefix("grounded_predicate:")?.parse::<usize>().ok())
        else {
            continue;
        };
        if !roots
            .iter()
            .any(|(k, v)| *k == root && v.reasons.contains(&format!("count_source:{j}")))
        {
            continue;
        }
        let mut summary = dep.clone();
        summary.reasons.clear();
        summaries.push((*j, root, summary));
    }
    for (id, row) in pairs.iter_mut() {
        if !matches!(row.status.as_str(), "candidate" | "unknown") || !row.counter.is_empty() {
            continue;
        }
        let (p, s) = &points[id];
        let mut paths = summaries.iter().filter_map(|(j, root, summary)| {
            if id == j || id == root {
                return None;
            }
            let (q, t) = &points[j];
            let (mapping, why) = transfer_frame(p, s, file(*j), q, t, summary, true)?;
            if mapping.len() != summary.mapping.len() {
                return None;
            }
            Some((mapping, why, j, root))
        });
        let Some((mapping, why, j, root)) = paths.next() else {
            continue;
        };
        if paths.next().is_some() {
            continue;
        }
        let dep = Pair {
            status: "local_support".into(),
            channels: row.channels.clone(),
            score: row.score,
            mapping,
            reasons: vec![
                why,
                format!("input_projection:{j}"),
                format!("grounded_predicate:{root}"),
                "dependency_only_not_predicate_equivalence".into(),
            ],
            attempts: 1,
            ..Default::default()
        };
        predicates.insert(*id, std::mem::replace(row, dep));
    }
    predicates
}

#[cfg(test)]
mod projection_tests {
    use super::*;
    fn find(src: &str, word: &str) -> Span {
        let i = src.find(word).unwrap();
        span(src, i, i + word.len())
    }
    fn role(kind: &str, owner: &str, span: Span) -> Role {
        Role {
            kind: kind.into(),
            owner: owner.into(),
            span,
            ..Default::default()
        }
    }
    #[test]
    fn dependency_requires_exact_instance_slot_and_revision() {
        let file = File {
            repo: "lib".into(),
            path: "logic.cc".into(),
            commit: "r1".into(),
            config: "debug".into(),
        };
        let src = "int relay(int size) { return size; }";
        let dst = "int result = relay(amount);";
        let site = Call {
            id: "resolved".into(),
            site: find(dst, "relay"),
            callee: file.clone(),
            definition: find(src, "relay"),
            confirmed: true,
        };
        let mut input = Slice {
            calls: vec![site.clone()],
            sources: vec![
                role("formal:0", "resolved@0", find(src, "int size")),
                role("argument:0", "resolved@0", find(dst, "amount")),
            ],
            ..Default::default()
        };
        let mut target = Slice {
            calls: vec![site],
            sources: vec![
                role("parameter:0", "size", find(src, "size")),
                role("slot:return", "size", find(dst, "amount")),
            ],
            ..Default::default()
        };
        let caller = Point {
            op: "projection".into(),
            outcome: "call".into(),
            effect: find(dst, dst),
            operands: vec![role("value", "amount", find(dst, "amount"))],
            ..Default::default()
        };
        let callee = Point {
            decl: find(src, "int relay(int size)"),
            operands: vec![role(
                "value",
                "size",
                span(
                    src,
                    src.rfind("size").unwrap(),
                    src.rfind("size").unwrap() + 4,
                ),
            )],
            ..Default::default()
        };
        let proof = Pair {
            mapping: vec![(2, 0)],
            status: "local_support".into(),
            ..Default::default()
        };
        assert_eq!(
            transfer(&caller, &input, &file, &callee, &target, &proof)
                .unwrap()
                .0,
            [(2, 0)]
        );
        let points = std::collections::BTreeMap::from([
            (1, (caller.clone(), input.clone())),
            (2, (callee.clone(), target.clone())),
        ]);
        let pending = Pair {
            status: "unknown".into(),
            gaps: vec!["operand_unresolved".into()],
            ..Default::default()
        };
        let mut pairs = [(1, pending.clone()), (2, proof.clone())];
        let predicates = propagate(&Duty::default(), &points, &mut pairs, |_| &file);
        assert_eq!(predicates[&1], pending);
        assert!(
            pairs[0]
                .1
                .reasons
                .iter()
                .any(|r| r == "dependency_only_not_predicate_equivalence")
        );
        target.calls[0].id = "another".into();
        assert!(transfer(&caller, &input, &file, &callee, &target, &proof).is_none());
        target.calls[0].id = "resolved".into();
        input.sources[1].kind = "argument:1".into();
        assert!(transfer(&caller, &input, &file, &callee, &target, &proof).is_none());
        input.sources[1].kind = "argument:0".into();
        input.calls[0].callee.commit = "r2".into();
        assert!(transfer(&caller, &input, &file, &callee, &target, &proof).is_none());
    }

    #[test]
    fn literal_count_requires_matching_projection_and_polarity() {
        let doc = "Block capacity must equal supplied literal Row length, else report";
        let src = "void inspect(RowLit& row){auto cfg=dynamic_cast<BlockType*>(desc); if(cfg && cfg->length != static_cast<int32_t>(row.items.size())) report(row);}";
        let mut d = Duty {
            subject: "Block".into(),
            action: "length".into(),
            stage: "compile".into(),
            op: "==".into(),
            modality: "must".into(),
            outcome: "diagnostic".into(),
            span: find(doc, doc),
            ..Default::default()
        };
        for (kind, owner, word) in [
            ("subject", "Block", "Block"),
            ("declared", "Block", "capacity"),
            ("actual", "supplied literal Row", "length"),
            ("owner", "Block", "Row"),
            ("literal", "Block", "literal"),
            (
                "conclusion",
                "Block",
                "must equal supplied literal Row length",
            ),
            ("modality", "Block", "must"),
            ("violation", "Block", "else report"),
            ("operator", "Block", "equal"),
        ] {
            let mut r = role(kind, owner, find(doc, word));
            if matches!(kind, "actual" | "declared") {
                r.unit = "count".into();
            }
            d.roles.push(r);
        }
        let mut p = Point {
            decl: find(src, "void inspect(RowLit& row)"),
            guard: find(src, "cfg->length != static_cast<int32_t>(row.items.size())"),
            controls: vec![find(
                src,
                "cfg && cfg->length != static_cast<int32_t>(row.items.size())",
            )],
            op: "!=".into(),
            truth: true,
            outcome: "diagnostic-build".into(),
            effect: find(src, "report(row)"),
            stage: "typecheck".into(),
            ..Default::default()
        };
        for (kind, owner, word) in [
            ("declared", "cfg", "cfg->length"),
            ("actual", "row", "static_cast<int32_t>(row.items.size())"),
        ] {
            let mut r = role(kind, owner, find(src, word));
            r.unit = "count".into();
            p.operands.push(r);
        }
        let mut s = Slice {
            sources: vec![
                role(
                    "definition:0",
                    "cfg",
                    find(src, "dynamic_cast<BlockType*>(desc)"),
                ),
                role("field:0", "cfg", p.operands[0].span.clone()),
                role("parameter:1", "row", find(src, "row")),
                role("type:1", "row", find(src, "RowLit&")),
                role("field:1", "row", find(src, "row.items")),
            ],
            ..Default::default()
        };
        let support = predicate::count_guard(&d, &p, &s).unwrap();
        assert_eq!(
            audit(&d, &p, &s, &support)["establishes_implementation"],
            false
        );
        p.truth = false;
        assert!(predicate::count_guard(&d, &p, &s).is_none());
        p.truth = true;
        d.subject = "Other".into();
        assert!(predicate::count_guard(&d, &p, &s).is_none());
        d.subject = "Block".into();
        s.sources.push(s.sources[0].clone());
        assert!(predicate::count_guard(&d, &p, &s).is_none());
    }
}
