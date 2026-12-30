//! S14 lexical inspection of structured source. Offsets are into the original
//! bytes, never into a preprocessed or comment-stripped copy. These are
//! source observations: no program reachability or call binding is asserted.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct Tok<'a> {
    s: &'a str,
    at: usize,
    line: usize,
    mate: usize,
}
fn lex(src: &str) -> Vec<Tok<'_>> {
    let b = src.as_bytes();
    let (mut i, mut line) = (0, 1);
    let mut out: Vec<Tok> = vec![];
    let mut stack: Vec<usize> = vec![];
    while i < b.len() {
        let start = i;
        let first = line;
        let c = b[i];
        i += 1;
        match c {
            b'\n' => {
                line += 1;
                continue;
            }
            _ if c.is_ascii_whitespace() => continue,
            b'/' if b.get(i) == Some(&b'/') => {
                i += 1;
                while i < b.len() && (b[i] != 10 || b[i - 1] == b'\\') {
                    line += usize::from(b[i] == 10);
                    i += 1
                }
                continue;
            }
            b'/' if b.get(i) == Some(&b'*') => {
                i += 1;
                while i < b.len() {
                    line += usize::from(b[i] == 10);
                    i += 1;
                    if b[i - 1] == b'*' && b.get(i) == Some(&b'/') {
                        i += 1;
                        break;
                    }
                }
                continue;
            }
            b'R' if b.get(i) == Some(&b'"') && src[i + 1..].find('(').is_some_and(|p| p <= 16) => {
                let p = i + 1 + src[i + 1..].find('(').unwrap();
                let end = format!("){}\"", &src[i + 1..p]);
                i = src[p + 1..]
                    .find(&end)
                    .map_or(b.len(), |n| p + 1 + n + end.len());
                line += b[start..i].iter().filter(|&&v| v == 10).count();
            }
            b'\'' | b'"' | b'`' => {
                while i < b.len() {
                    let d = b[i];
                    line += usize::from(d == 10);
                    i += 1;
                    if d == c {
                        break;
                    }
                    if d == b'\\' && i < b.len() {
                        line += usize::from(b[i] == 10);
                        i += 1
                    }
                }
            }
            _ if c.is_ascii_alphanumeric() || c == b'_' || c >= 128 => {
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || b[i] == b'_'
                        || b[i] >= 128
                        || (c.is_ascii_digit()
                            && b[i] == 39
                            && b.get(i + 1).is_some_and(u8::is_ascii_hexdigit)))
                {
                    i += 1
                }
            }
            _ if matches!(
                b.get(start..=i),
                Some(
                    b"=="
                        | b"!="
                        | b">="
                        | b"<="
                        | b"&&"
                        | b"||"
                        | b"->"
                        | b"::"
                        | b"=>"
                        | b"++"
                        | b"--"
                        | b"+="
                        | b"-="
                )
            ) =>
            {
                i += 1
            }
            _ => {}
        }
        let id = out.len();
        let mut tok = Tok {
            s: &src[start..i],
            at: start,
            line: first,
            mate: id,
        };
        if matches!(c, b'(' | b'[' | b'{') {
            stack.push(id)
        }
        if matches!(c, b')' | b']' | b'}')
            && let Some(&j) = stack.last()
            && matches!((out[j].s, c), ("(", b')') | ("[", b']') | ("{", b'}'))
        {
            stack.pop();
            out[j].mate = id;
            tok.mate = j
        }
        out.push(tok)
    }
    out
}

pub(super) fn tokens(text: &str) -> Vec<Span> {
    lex(text)
        .into_iter()
        .map(|t| Span {
            start: t.at,
            end: t.at + t.s.len(),
            line: t.line,
            text: t.s.to_string(),
        })
        .collect()
}
type Range = (usize, usize);
struct Unit<'a> {
    src: &'a str,
    t: Vec<Tok<'a>>,
    cj: bool,
}
fn identifier(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == 95 || *b >= 128)
}
fn comparison(s: &str) -> bool {
    matches!(s, "==" | "!=" | "<" | ">" | "<=" | ">=" | "is" | "in")
}
fn is_control(s: &str) -> bool {
    matches!(s, "if" | "while" | "for" | "switch" | "catch" | "match")
}
fn features<'a>(t: &'a [Tok<'a>]) -> impl Iterator<Item = &'a str> {
    t.iter().map(|v| v.s).filter(|v| {
        v.len() > 1
            && v.len() <= 96
            && identifier(v)
            && !matches!(
                *v,
                "if" | "return"
                    | "const"
                    | "auto"
                    | "bool"
                    | "static"
                    | "void"
                    | "true"
                    | "false"
                    | "this"
                    | "std"
                    | "static_cast"
                    | "for"
                    | "else"
                    | "let"
                    | "var"
                    | "func"
            )
    })
}
fn stage(decl: &str, effect: &str, outcome: &str) -> String {
    let s = decl.to_ascii_lowercase();
    // Stage hints are retrieval features only, not evidence of execution.
    if outcome == "generate" || (s.contains("builder") && s.contains("generate")) {
        "generation"
    } else if s.contains("parse") || s.contains("lexer") {
        "parse"
    } else if s.contains("analysis") || s.contains("propagation") {
        "analysis"
    } else if s.contains("typecheck") || effect.contains("sema_") {
        "typecheck"
    } else if outcome == "throw" {
        "runtime"
    } else {
        "unknown"
    }
    .into()
}
fn kind(text: &str) -> (&'static str, &'static str) {
    let s = text.to_ascii_lowercase();
    if s.as_bytes().first().is_some_and(u8::is_ascii_digit)
        || matches!(text, "false" | "true" | "nullptr" | "null")
    {
        return ("constant", "");
    }
    if s.contains("byte") || s.contains("sizeof") {
        return ("value", "bytes");
    }
    if s.contains(".size(") || s.contains("->size(") || s.contains(".count(") || s.contains(".len(")
    {
        return ("actual", "count");
    }
    if s == "size"
        || s.ends_with("->size")
        || s.ends_with(".size")
        || s.ends_with("length")
        || s == "len"
    {
        return ("declared", "count");
    }
    if s.contains("index") || s.contains("idx") || s.contains("subscript") {
        return ("index", "index");
    }
    if s.contains("element") || s.contains("elem") || s.contains("typeargs[") {
        return ("element", "");
    }
    if s.contains("limit") || s.contains("bound") || s.contains("max") || s.contains("min") {
        return ("limit", "");
    }
    if s.contains("type") || s.ends_with("ty") || s.contains("ty(") {
        return ("type", "type");
    }
    if s.contains("param") {
        return ("parameter", "");
    }
    if s.contains("arg") {
        return ("argument", "");
    }
    ("value", "")
}
impl Unit<'_> {
    fn s(&self, i: usize) -> &str {
        self.t.get(i).map_or("", |t| t.s)
    }
    fn next(&self, i: usize) -> usize {
        self.t[i].mate.max(i) + 1
    }
    fn span(&self, (a, b): Range) -> Span {
        let u = self.t[a];
        let v = self.t[b - 1];
        let end = v.at + v.s.len();
        Span {
            start: u.at,
            end,
            line: u.line,
            text: self.src[u.at..end].into(),
        }
    }
    fn role(&self, r: Range) -> Role {
        let span = self.span(r);
        let (kind, unit) = kind(&span.text);
        let owner = self.t[r.0..r.1]
            .windows(2)
            .find(|w| identifier(w[0].s) && matches!(w[1].s, "." | "->" | "["))
            .map_or("", |w| w[0].s);
        Role {
            kind: kind.into(),
            owner: owner.into(),
            unit: unit.into(),
            span,
        }
    }
    // Recover a full signature, including qualified operators and multiline
    // parameters. A control header or anonymous inner block is not a declaration.
    fn signature(&self, open: usize) -> Option<Range> {
        let lo = open.saturating_sub(160);
        let mut i = open;
        // A trailing constructor initializer is not the name of the
        // declaration. Walk the comma-separated initializer list backwards.
        while i > lo + 2 && self.s(i - 1) == ")" {
            let arg = self.t[i - 1].mate;
            if arg <= lo + 1 || arg >= i - 1 || !identifier(self.s(arg - 1)) {
                break;
            }
            if self.s(arg - 2) == ":" && arg >= 3 && self.s(arg - 3) == ")" {
                i = arg - 2;
                break;
            }
            if self.s(arg - 2) != "," {
                break;
            }
            i = arg - 2;
        }
        while i > lo {
            i -= 1;
            match self.s(i) {
                "}" | "{" | ";" | "=" => return None,
                ")" => {
                    let l = self.t[i].mate;
                    if l == i || l == 0 {
                        return None;
                    }
                    let name = self.s(l - 1);
                    if is_control(name)
                        || matches!(
                            name,
                            "constexpr" | "noexcept" | "requires" | "sizeof" | "return" | "]"
                        )
                    {
                        return None;
                    }
                    if !identifier(name) && !(l > 1 && self.s(l - 2) == "operator") {
                        return None;
                    }
                    let mut start = l - 1;
                    while start > lo && !matches!(self.s(start - 1), ";" | "{" | "}" | ":" | "#") {
                        if self.t[start].line > self.t[start - 1].line
                            && self.t[start - 1].line + 3 < self.t[l].line
                        {
                            break;
                        }
                        start -= 1;
                    }
                    if start > 0 && self.s(start - 1) == "#" {
                        let directive_line = self.t[start - 1].line;
                        while start < l - 1 && self.t[start].line == directive_line {
                            start += 1
                        }
                    }
                    if self.t[open].at - self.t[start].at > 1536 {
                        return None;
                    }
                    return Some((start, open));
                }
                _ => {}
            }
        }
        None
    }
    fn statement(&self, a: usize, end: usize) -> usize {
        let mut i = a;
        while i < end && i - a < 192 {
            if self.s(i) == ";"
                || self.s(i) == "}"
                || (self.cj
                    && i > a
                    && self.t[i].line > self.t[i - 1].line
                    && !matches!(self.s(i - 1), "=" | "." | "&&" | "||" | ","))
            {
                break;
            }
            i = self.next(i)
        }
        i.min(end)
    }
    fn split(&self, (a, b): Range, ops: &[&str]) -> Vec<Range> {
        let mut out = vec![];
        let mut i = a;
        let mut start = a;
        while i < b {
            if ops.contains(&self.s(i)) {
                if start < i {
                    out.push((start, i))
                }
                start = i + 1
            }
            i = self.next(i)
        }
        if start < b {
            out.push((start, b))
        }
        out
    }
    fn atoms(&self, (mut a, mut b): Range, depth: usize, out: &mut Vec<Range>) {
        if a >= b {
            return;
        }
        while self.s(a) == "(" && self.t[a].mate == b - 1 && a + 2 < b {
            a += 1;
            b -= 1
        }
        let pieces = self.split((a, b), &["&&", "||"]);
        if pieces.len() > 1 && depth < 8 {
            for p in pieces {
                self.atoms(p, depth + 1, out)
            }
        } else {
            out.push((a, b))
        }
    }
    // A constructor name alone does not establish a generated comparison.
    // Require a two-input integer comparison expression, and still report
    // code generation as conditional evidence, never a runtime outcome.
    fn integer_builder(&self, (a, b): Range) -> Option<(String, Vec<Role>)> {
        if b <= a + 3 || self.s(b - 1) != ")" {
            return None;
        }
        let l = self.t[b - 1].mate;
        if l <= a || l >= b - 1 {
            return None;
        }
        let opcode = self.s(l - 1).to_ascii_lowercase();
        let (_, pred) = opcode.rsplit_once("icmp")?;
        let cmp = match pred.trim_start_matches('_') {
            "eq" => "==",
            "ne" => "!=",
            "ult" | "slt" => "<",
            "ule" | "sle" => "<=",
            "ugt" | "sgt" => ">",
            "uge" | "sge" => ">=",
            _ => return None,
        };
        let args = self.split((l + 1, b - 1), &[","]);
        (args.len() == 2).then(|| (cmp.into(), args.into_iter().map(|r| self.role(r)).collect()))
    }
    fn operands(&self, (a, b): Range) -> (String, Vec<Role>) {
        let mut i = a;
        while i < b {
            let s = self.s(i);
            if s == "<" && i > a && identifier(self.s(i - 1)) {
                let mut k = i + 1;
                while k < b && k - i < 32 && self.s(k) != ">" {
                    k += 1
                }
                if k + 1 < b && matches!(self.s(k + 1), "(" | "::" | ".") {
                    i = k + 1;
                    continue;
                }
            }
            if comparison(s) && i > a && i + 1 < b {
                return (s.into(), vec![self.role((a, i)), self.role((i + 1, b))]);
            }
            i = self.next(i)
        }
        let neg = self.s(a) == "!" && a + 1 < b;
        let start = a + usize::from(neg);
        let mut slots = vec![];
        if self.s(b - 1) == ")" && self.t[b - 1].mate > start {
            let l = self.t[b - 1].mate;
            // Keep template arguments distinct from runtime argument positions.
            // Without declaration resolution their type/value status is open.
            if l >= start + 3
                && self.s(l - 1) == ">"
                && let Some(left) = (start + 1..l - 1).rev().find(|&k| self.s(k) == "<")
                && identifier(self.s(left - 1))
                && left + 1 < l - 1
                && self.t[left + 1..l - 1]
                    .iter()
                    .all(|t| identifier(t.s) || matches!(t.s, "::" | "&" | "*" | ","))
            {
                for arg in self.split((left + 1, l - 1), &[","]).into_iter().take(4) {
                    let mut generic = self.role(arg);
                    generic.kind = "template".into();
                    generic.owner = self.s(left - 1).to_owned();
                    slots.push(generic);
                }
            }
            for arg in self.split((l + 1, b - 1), &[","]).into_iter().take(8) {
                slots.push(self.role(arg))
            }
        }
        if slots.is_empty() {
            slots.push(self.role((start, b)))
        }
        (if neg { "!" } else { "bool" }.into(), slots)
    }
}
#[derive(Clone, Copy)]
struct Branch {
    test: Range,
    truth: bool,
    end: usize,
    first: usize,
}
fn consequence(t: &[Tok]) -> Option<&'static str> {
    let first = t.first()?.s;
    match first {
        "throw" | "raise" => return Some("throw"),
        "return" | "co_return" => return Some("return"),
        "break" | "continue" => return Some("filter"),
        _ => {}
    }
    for (n, w) in t.windows(2).enumerate() {
        if w[1].s != "(" || !identifier(w[0].s) {
            continue;
        }
        let op = w[0].s.to_ascii_lowercase();
        let member = n > 0 && matches!(t[n - 1].s, "." | "->" | "::");
        if op.contains("assert") {
            return Some("assertion");
        }
        // Only the call shape is recorded here. Report-like queries, e.g.
        // checking a flag on a diagnostics object, cannot stand for emission.
        if (op.starts_with("report") || op.starts_with("emit"))
            && (op.contains("diag")
                || op.contains("error")
                || op.contains("warning")
                || member && n > 1 && t[n - 2].s.to_ascii_lowercase().contains("diag"))
        {
            return Some("diagnostic");
        }
        if op.starts_with("diag")
            || op.starts_with("builddiag")
            || (member && op == "error" && t.get(n + 2).is_some_and(|v| v.s != ")"))
        {
            return Some("diagnostic-build");
        }
        if member
            && op.starts_with("set")
            && (op.ends_with("type") || op.ends_with("ty") && op.len() <= 6)
        {
            return Some("type");
        }
        if op.contains("erase")
            || op.contains("filter")
            || op.contains("remove")
            || op.contains("sort")
            || op.contains("priority")
        {
            return Some("filter");
        }
        if op.starts_with("create")
            && (op.contains("cmp")
                || op.contains("cond")
                || op.contains("throw")
                || op.contains("exception")
                || op.contains("unreachable"))
        {
            return Some("generate");
        }
    }
    // Local declarations feed the use/definition slice. A mere assignment
    // to a new temporary is not itself a branch or a filter.
    if let Some(n) = t.iter().position(|v| v.s == "=") {
        if n == 1
            || t[..n].iter().any(|v| matches!(v.s, "." | "->" | "["))
            || t.get(n + 1)
                .is_some_and(|v| matches!(v.s, "true" | "false"))
        {
            return Some("value");
        }
    }
    None
}

#[derive(Default)]
struct BuilderPath {
    comparisons: Vec<Range>,
    controls: Vec<Range>,
    blocks: [String; 2],
    arm: Option<usize>,
}

struct Function {
    decl: Span,
    sig: Range,
    branches: Vec<Branch>,
    exits: Vec<Branch>,
    initializers: Vec<(Range, usize)>,
    defs: BTreeMap<String, Range>,
}
impl Unit<'_> {
    // A small, intraprocedural constructor template. Resolve the branch
    // predicate through local definitions, then require the exact label
    // operand to be selected before taking an exception-producing site.
    // This evidence remains conditional on builder API and final lowering.
    fn builder_path(
        &self,
        f: &Function,
        row: Range,
        path: &mut BuilderPath,
        cpp: &[Range],
        out: &mut Vec<Point>,
    ) {
        let (i, h) = row;
        if h < i + 3 || self.s(h - 1) != ")" || h - i > 120 {
            return;
        }
        let l = self.t[h - 1].mate;
        if l <= i || l >= h - 1 {
            return;
        }
        let name = self.s(l - 1).to_ascii_lowercase();
        if name.ends_with("condbr") || name.ends_with("condbranch") {
            *path = BuilderPath::default();
            let args = self.split((l + 1, h - 1), &[","]);
            if args.len() != 3
                || args
                    .iter()
                    .any(|&(x, y)| y != x + 1 || !identifier(self.s(x)))
            {
                return;
            }
            path.blocks = [self.s(args[1].0).into(), self.s(args[2].0).into()];
            if path.blocks[0] == path.blocks[1] {
                return;
            }
            let Some(&test) = f.defs.get(self.s(args[0].0)) else {
                return;
            };
            if test.1 - test.0 > 120 {
                return;
            }
            if self.integer_builder(test).is_some() {
                path.comparisons.push(test)
            } else if self.s(test.1 - 1) == ")" {
                let open = self.t[test.1 - 1].mate;
                if open <= test.0 || open >= test.1 - 1 {
                    return;
                }
                let combine = self.s(open - 1).to_ascii_lowercase();
                if !(combine.ends_with("or") || combine.ends_with("and"))
                    || combine.ends_with("xor")
                {
                    return;
                }
                let terms = self.split((open + 1, test.1 - 1), &[","]);
                if terms.len() != 2 {
                    return;
                }
                let mut comparisons = vec![];
                for (x, y) in terms {
                    if y != x + 1 {
                        return;
                    }
                    let Some(&cmp) = f.defs.get(self.s(x)) else {
                        return;
                    };
                    if cmp.1 > test.0 || cmp.1 - cmp.0 > 120 || self.integer_builder(cmp).is_none()
                    {
                        return;
                    }
                    comparisons.push(cmp);
                }
                path.comparisons = comparisons;
                path.controls.push(test);
            }
            path.controls.push(row);
        } else if name.contains("insert") && name.ends_with("point") {
            path.arm = if h == l + 3 {
                path.blocks.iter().position(|v| v == self.s(l + 1))
            } else {
                None
            };
            if path.arm.is_some() && path.controls.len() <= 3 {
                path.controls.push(row)
            }
        } else if (name.contains("exception") || name.contains("throw"))
            && !path.controls.is_empty()
            && let Some(arm) = path.arm
        {
            for &cmp in &path.comparisons {
                let before = out.len();
                self.emit(
                    f,
                    Branch {
                        test: cmp,
                        truth: arm == 0,
                        end: h,
                        first: i,
                    },
                    row,
                    "generate",
                    cpp,
                    out,
                );
                for point in &mut out[before..] {
                    point
                        .controls
                        .extend(path.controls.iter().map(|r| self.span(*r)));
                    point.unknown.push("builder-path-conditional".into());
                }
            }
        } else if name.ends_with("unreachable") {
            path.arm = None
        }
    }

    // A call consuming a freshly computed input is an operand transfer site,
    // not a second call graph. Never claim the callee has been resolved.
    fn transfer(
        &self,
        f: &Function,
        row: Range,
        wrapper: bool,
        cpp: &[Range],
        out: &mut Vec<Point>,
    ) {
        let (a, b) = row;
        if b <= a + 3 || b - a > 96 || self.s(b - 1) != ")" {
            return;
        }
        let l = self.t[b - 1].mate;
        if l <= a || l >= b - 2 || !identifier(self.s(l - 1)) {
            return;
        }
        // A guarded assignment has two independently relevant expressions:
        // the guard governing the write and the call producing the value.
        // Keep both. Do not shift argument numbers by the assignment target.
        let start = if a + 2 < l && identifier(self.s(a)) && self.s(a + 1) == "=" {
            a + 2
        } else {
            a
        };
        if !self.t[start..l].iter().enumerate().all(|(j, v)| {
            if j % 2 == 0 {
                identifier(v.s)
            } else {
                matches!(v.s, "." | "::" | "->")
            }
        }) {
            return;
        }
        let args = self.split((l + 1, b - 1), &[","]);
        // A comma inside an unparsed template-id cannot delimit slots.
        // Keep the original control point and defer such calls to the AST.
        let mut nested = 0usize;
        for t in &self.t[l + 1..b - 1] {
            match t.s {
                "<" => nested += 1,
                ">" => nested = nested.saturating_sub(1),
                "," if nested > 0 => return,
                _ => {}
            }
        }
        let guarded = !f.branches.is_empty() && args.len() >= 2;
        if args.is_empty() || args.len() > 8 {
            return;
        }
        let mut input = None;
        for &(x, y) in &args {
            if x + 1 == y
                && let Some(&(lo, hi)) = f.defs.get(self.s(x))
                && hi + 1 == a
                && hi > lo
                && hi - lo < 80
                && self.s(hi - 1) == ")"
                && self.t[lo..hi]
                    .iter()
                    .any(|t| matches!(t.s, "." | "->" | "::"))
            {
                input = Some((lo, hi));
                break;
            }
        }
        // A composed receiver, argument pack or conditional argument
        // carries a structural path even without a preceding assignment.
        // Also retain invocation on a value freshly passed as part of
        // the previous aggregate argument list, without assuming aliasing.
        let receiver_depth = self.t[a..l]
            .iter()
            .filter(|t| matches!(t.s, "." | "->"))
            .count();
        let aggregate = args
            .iter()
            .any(|&(x, y)| self.s(x) == "{" || self.t[x..y].iter().any(|t| t.s == "?"));
        let forwarded = receiver_depth > 0
            && args.len() == 1
            && args[0].1 == args[0].0 + 1
            && identifier(self.s(args[0].0))
            && self.s(a.saturating_sub(2)) == ")"
            && self.t[a - 2].mate < a - 2
            && self.t[a - 2].mate >= f.sig.1
            && a - self.t[a - 2].mate < 96
            && self.t[self.t[a - 2].mate..a - 2]
                .windows(2)
                .any(|w| w[0].s == "{" && w[1].s == self.s(args[0].0));
        if input.is_none()
            && !guarded
            && !aggregate
            && receiver_depth < 2
            && !forwarded
            && (!wrapper
                || args
                    .iter()
                    .any(|&(x, y)| y != x + 1 || !identifier(self.s(x))))
        {
            return;
        }
        let before = out.len();
        self.emit(
            f,
            Branch {
                test: input.unwrap_or((start, b)),
                truth: true,
                first: a,
                end: b,
            },
            row,
            "call",
            cpp,
            out,
        );
        for point in &mut out[before..] {
            point.op = "projection".into();
            point.unknown.push("call-binding-required".into());
            if f.branches
                .iter()
                .any(|br| self.s(br.test.0.saturating_sub(1)) == "case")
            {
                point.unknown.push("switch-fallthrough-unchecked".into());
            }
            if input.is_some() {
                point.unknown.push("argument-source-candidate".into());
            }
            point.operands = args.iter().map(|&arg| self.role(arg)).collect();
            if point.stage == "unknown"
                && f.decl.text.to_ascii_lowercase().contains("builder")
                && f.branches
                    .iter()
                    .any(|v| self.t[v.test.0..v.test.1].iter().any(|t| t.s == ":"))
            {
                point.stage = "generation".into();
                point.unknown.push("generated-target-unobserved".into());
            }
        }
    }
    // Only a direct terminating statement in a simple compound block can
    // constrain a subsequent sibling. Do not inherit exits nested in a loop,
    // switch, conditional, preprocessor arm or callback.
    fn direct_exit(&self, begin: usize, end: usize) -> bool {
        let mut i = begin;
        while i < end && i - begin < 160 {
            if matches!(self.s(i), "return" | "throw" | "continue" | "break") {
                return true;
            }
            if is_control(self.s(i))
                || matches!(self.s(i), "#" | "{" | "}" | "else" | "case" | "goto")
            {
                return false;
            }
            let h = self.statement(i, end);
            if self.s(h) != ";" {
                return false;
            }
            i = h + 1;
        }
        false
    }
    // Preserve each conditional projection of an argument to a type setter.
    // The surrounding statement is the result site; neither projection
    // proves an ABI conversion or the execution of a particular overload.
    fn write_projection(&self, f: &Function, row: Range, cpp: &[Range], out: &mut Vec<Point>) {
        let (a, b) = row;
        if b - a > 144 {
            return;
        }
        let Some(q) = (a..b).find(|&j| self.s(j) == "?") else {
            return;
        };
        if self.t[q + 1..b].iter().any(|t| t.s == "?") {
            return;
        }
        let mut left = q;
        while left > a {
            let prev = left - 1;
            if matches!(self.s(prev), "(" | "," | "{" | "=" | "[") {
                break;
            }
            left = self.t[prev].mate.min(prev);
        }
        if left == q {
            return;
        }
        let mut h = q + 1;
        let mut split = None;
        while h < b && !matches!(self.s(h), "," | "}" | ")" | "]") {
            if self.s(h) == ":" {
                split = Some(h)
            }
            h = self.next(h);
        }
        let Some(m) = split else { return };
        if m == q + 1 || m + 1 >= h || h > b {
            return;
        }
        for (truth, projection) in [(true, (q + 1, m)), (false, (m + 1, h))] {
            let before = out.len();
            self.emit(
                f,
                Branch {
                    test: (left, q),
                    truth,
                    end: b,
                    first: a,
                },
                row,
                "type",
                cpp,
                out,
            );
            for point in &mut out[before..] {
                let mut result = self.role(projection);
                result.kind = "projection".into();
                point.operands.push(result);
                point.unknown.push("type-write-projection".into());
            }
        }
    }
    // Backward links from an enclosing predicate to its local boolean
    // definition and from an induction seed to a selector domain. A source
    // assertion is context only: build options may disable it altogether.
    fn guard_inputs(&self, f: &Function, operands: &mut Vec<Role>, unknown: &mut Vec<String>) {
        for branch in f.branches.iter().rev().take(6) {
            let (a, b) = branch.test;
            if b <= a || b - a > 128 {
                continue;
            }
            for i in a..b {
                if !identifier(self.s(i))
                    || matches!(self.s(i - 1), "." | "->" | "::")
                    || matches!(self.s(i + 1), "." | "->" | "::" | "(")
                {
                    continue;
                }
                let Some(&(lo, hi)) = f.defs.get(self.s(i)) else {
                    continue;
                };
                if hi >= a
                    || lo < 3
                    || hi - lo > 96
                    || a - hi > 192
                    || self.s(lo - 3) != "bool"
                    || self.s(lo - 1) != "="
                    || self.t[hi..a].iter().any(|t| matches!(t.s, "}" | "#"))
                    || !self.t[lo..hi]
                        .iter()
                        .any(|t| matches!(t.s, "&&" | "||" | "==" | "!="))
                {
                    continue;
                }
                let mut role = self.role((i, i + 1));
                role.kind = "control-input".into();
                role.owner = role.span.text.clone();
                if !operands.contains(&role) {
                    operands.push(role)
                }
                break;
            }
        }
        for &((a, b), _) in f.initializers.iter().rev().take(4) {
            if b < a + 3 || self.s(b - 2) != "=" || !identifier(self.s(b - 1)) {
                continue;
            }
            let Some(&(lo, hi)) = f.defs.get(self.s(b - 1)) else {
                continue;
            };
            if hi >= a
                || hi - lo > 96
                || a - hi > 128
                || self.t[hi..a].iter().any(|t| matches!(t.s, "}" | "#"))
            {
                continue;
            }
            let Some(q) = (lo..hi).find(|&i| self.s(i) == "?") else {
                continue;
            };
            let Some(eq) = (lo..q).find(|&i| self.s(i) == "==") else {
                continue;
            };
            if eq <= lo || eq + 1 >= q {
                continue;
            }
            let same = |x: usize, y: usize| {
                y - x == q - lo
                    && self.t[x..y]
                        .iter()
                        .zip(&self.t[lo..q])
                        .all(|(a, b)| a.s == b.s)
            };
            for start in (f.sig.1 + 1..lo).rev().take(128) {
                if matches!(self.s(start), "}" | "#") {
                    break;
                }
                if self.s(start + 1) != "("
                    || !self.s(start).to_ascii_lowercase().contains("assert")
                {
                    continue;
                }
                let end = self.t[start + 1].mate;
                if end <= start + 2 || end >= lo || end - start > 96 {
                    continue;
                }
                let terms = self.split((start + 2, end), &["||"]);
                if terms.len() < 2
                    || !terms.iter().any(|&(x, y)| same(x, y))
                    || !terms.iter().all(|&(x, y)| {
                        y > x + eq - lo + 1
                            && self.t[x..=x + eq - lo]
                                .iter()
                                .zip(&self.t[lo..=eq])
                                .all(|(a, b)| a.s == b.s)
                    })
                {
                    continue;
                }
                let mut role = self.role((start + 2, end));
                role.kind = "selector-domain".into();
                operands.push(role);
                unknown.push("assertion-applicability-unconfirmed".into());
                return;
            }
        }
    }
    fn emit(
        &self,
        f: &Function,
        branch: Branch,
        effect: Range,
        result: &str,
        cpp: &[Range],
        out: &mut Vec<Point>,
    ) {
        let mut atoms = vec![];
        let (a, b) = branch.test;
        if a >= b || effect.0 >= effect.1 || b > self.t.len() || effect.1 > self.t.len() {
            return;
        }
        let truncated = b - a > 192 || self.t[b - 1].at - self.t[a].at > 2048;
        let guard = if truncated { (a, a + 1) } else { branch.test };
        self.atoms(guard, 0, &mut atoms);
        // A conjunction of plain boolean slots tests joint availability.
        // Retain the complete test and each operand separately. Keep the
        // existing atom projection for mixed or nested conditions.
        let joint = atoms.len() > 1
            && atoms.len() <= 8
            && atoms
                .iter()
                .all(|&(a, b)| b == a + 1 && identifier(self.s(a)))
            && self.t[guard.0..guard.1]
                .iter()
                .all(|t| identifier(t.s) || t.s == "&&");
        if joint {
            atoms = vec![guard];
        }
        let limited = atoms.len() > 16;
        let clip =
            effect.1 - effect.0 > 192 || self.t[effect.1 - 1].at - self.t[effect.0].at > 2048;
        let effect = if clip {
            (effect.0, effect.0 + 1)
        } else {
            effect
        };
        for atom in atoms.into_iter().take(16) {
            let (op, mut operands) = if joint {
                (
                    "bool".to_string(),
                    self.split(guard, &["&&"])
                        .into_iter()
                        .map(|r| self.role(r))
                        .collect(),
                )
            } else if result == "generate" {
                self.integer_builder(atom)
                    .unwrap_or_else(|| self.operands(atom))
            } else {
                self.operands(atom)
            };
            let effect_span = self.span(effect);
            let stage = stage(&f.decl.text, &effect_span.text, result);
            let mut unknown = vec![];
            if self.t[atom.0..atom.1]
                .iter()
                .any(|t| t.s.ends_with("_cast"))
            {
                unknown.push("conversion-domain".into());
            }
            if limited || truncated || clip {
                unknown.push("statement-budget".into())
            }
            if result == "diagnostic" {
                unknown.push("diagnostic-visibility".into());
            }
            if result == "diagnostic-build" {
                unknown.push("diagnostic-commit".into())
            }
            if result == "generate" {
                unknown.push("generated-target-unobserved".into())
            }
            if self.s(atom.0.saturating_sub(1)) == "case" {
                unknown.push("switch-fallthrough-unchecked".into());
            }
            if result == "branch" {
                unknown.push("open-consequence".into())
            }
            let mut controls = Vec::new();
            for &r in cpp
                .iter()
                .chain(f.branches.iter().map(|p| &p.test))
                .chain(f.initializers.iter().map(|(init, _)| init))
                .chain(
                    f.exits
                        .iter()
                        .rev()
                        .filter(|p| p.first <= effect.0)
                        .map(|p| &p.test),
                )
                .chain(std::iter::once(&guard))
            {
                if r != atom && r.1 > r.0 && r.1 <= self.t.len() {
                    if controls.len() >= 8 || self.t[r.1 - 1].at - self.t[r.0].at > 1024 {
                        unknown.push("control-budget".into());
                        break;
                    }
                    if !controls.iter().any(|s: &Span| s.start == self.t[r.0].at) {
                        controls.push(self.span(r))
                    }
                }
            }
            if !cpp.is_empty() {
                unknown.push("build-condition".into())
            }
            if f.exits.iter().any(|p| p.first <= effect.0) || f.branches.iter().any(|b| !b.truth) {
                unknown.push("preceding-branch-failed".into())
            }
            if atom != guard {
                unknown.push("compound-guard".into())
            }
            let mut terms = Vec::new();
            for name in features(&self.t[atom.0..atom.1])
                .chain(features(&self.t[effect.0..effect.1]))
                .chain(features(&self.t[guard.0..guard.1]))
                .take(36)
            {
                if !terms.iter().any(|v: &String| v == name) {
                    terms.push(name.to_owned())
                }
                if let Some(&(l, h)) = f.defs.get(name) {
                    for word in features(&self.t[l..h]).take(10) {
                        if !terms.iter().any(|s| s == word) {
                            terms.push(word.to_owned())
                        }
                    }
                }
                if terms.len() >= 32 {
                    break;
                }
            }
            for word in features(&self.t[f.sig.0..f.sig.1]).take(12) {
                if !terms.iter().any(|s| s == word) {
                    terms.push(word.to_owned())
                }
            }
            // Keep non-positional result and guard inputs separate from
            // the tested argument slots. A preceding receiver observation
            // need not control whether the final report executes.
            if result == "diagnostic"
                && effect.0 + 3 < effect.1
                && identifier(self.s(effect.0))
                && matches!(self.s(effect.0 + 1), "." | "->")
                && self.s(effect.0 + 3) == "("
                && !comparison(&op)
            {
                let mut receiver = self.role((effect.0, effect.0 + 1));
                receiver.owner = receiver.span.text.clone();
                receiver.kind = "receiver".into();
                operands.push(receiver);
            }
            if result.starts_with("diagnostic") && !comparison(&op) {
                self.guard_inputs(f, &mut operands, &mut unknown);
            }
            out.push(Point {
                decl: f.decl.clone(),
                guard: self.span(atom),
                effect: self.span(effect),
                truth: branch.truth,
                op,
                operands,
                outcome: result.into(),
                stage,
                controls,
                terms,
                unknown,
            });
        }
    }
    // A projection records the precise producer and destination as
    // source observations. Neither a condition nor an executed write
    // can be inferred merely from the presence of a projection.
    fn projection(
        &self,
        f: &Function,
        source: Range,
        dest: Range,
        cpp: &[Range],
        out: &mut Vec<Point>,
    ) {
        if source.0 >= source.1
            || dest.1 - dest.0 > 96
            || self.t[dest.1 - 1].at - self.t[dest.0].at > 1024
        {
            return;
        }
        let before = out.len();
        self.emit(
            f,
            Branch {
                test: source,
                truth: true,
                first: dest.0,
                end: dest.1,
            },
            dest,
            "value",
            cpp,
            out,
        );
        for p in &mut out[before..] {
            p.op = "projection".into();
            p.unknown.push("value-flow-unconfirmed".into());
            p.operands = vec![self.role(source)];
        }
    }
    fn body(
        &self,
        sig: Range,
        open: usize,
        close: usize,
        cpp: &mut Vec<Range>,
        out: &mut Vec<Point>,
        depth: usize,
    ) {
        let mut f = Function {
            decl: self.span(sig),
            sig,
            branches: vec![],
            exits: vec![],
            initializers: vec![],
            defs: BTreeMap::new(),
        };
        if !self.cj
            && let Some(colon) =
                (sig.0 + 1..open).find(|&j| self.s(j) == ":" && self.s(j - 1) == ")")
        {
            for (a, b) in self.split((colon + 1, open), &[","]) {
                if b > a + 3
                    && identifier(self.s(a))
                    && self.s(a + 1) == "("
                    && self.t[a + 1].mate == b - 1
                {
                    let source = (a + 2, b - 1);
                    if source.1 - source.0 > 64
                        || !self.t[source.0..source.1].iter().any(|t| {
                            identifier(t.s) && self.t[sig.0..colon].iter().any(|p| p.s == t.s)
                        })
                    {
                        continue;
                    }
                    self.projection(&f, source, (a, b), cpp, out);
                }
            }
        }
        let mut i = open + 1;
        let mut scopes = vec![close];
        let mut builder = BuilderPath::default();
        while i < close {
            let k = self.s(i);
            while scopes.last().is_some_and(|&end| end <= i) {
                scopes.pop();
            }
            if k == "{" && self.t[i].mate > i {
                scopes.push(self.t[i].mate)
            }
            f.exits.retain(|br| i < br.end);
            f.initializers.retain(|&(_, end)| i < end);
            let previous = f.branches.last().copied().filter(|b| i == b.end && b.truth);
            f.branches.retain(|br| i < br.end);
            if k == "else"
                && let Some(prev) = previous
            {
                let block = i + 1;
                let end = if self.s(block) == "{" {
                    self.t[block].mate + 1
                } else if self.s(block) == "if" && self.s(block + 1) == "(" {
                    let after = self.t[block + 1].mate + 1;
                    if self.s(after) == "{" {
                        self.t[after].mate + 1
                    } else {
                        (self.statement(after, close) + 1).min(close)
                    }
                } else {
                    (self.statement(block, close) + 1).min(close)
                };
                f.branches.push(Branch {
                    test: prev.test,
                    truth: false,
                    end,
                    first: usize::MAX,
                });
            }
            if k == "#" {
                i = self.directive(i, cpp);
                continue;
            }
            if matches!(k, "{" | "}" | ";" | "else") {
                i += 1;
                continue;
            }
            if matches!(k, "case" | "default") {
                let j = (i + 1..close.min(i + 32)).find(|&p| self.s(p) == ":");
                if let Some(j) = j {
                    if let Some(br) = f.branches.last().copied() {
                        // The selector owns each case until the next label
                        // at this nesting level, excluding nested switches.
                        let mut until = j + 1;
                        while until < br.end
                            && until < close
                            && !matches!(self.s(until), "case" | "default")
                        {
                            until = self.next(until);
                        }
                        if j > i + 1 && k == "case" {
                            f.branches.push(Branch {
                                test: (i + 1, j),
                                truth: true,
                                end: until,
                                first: usize::MAX,
                            });
                        }
                    }
                    i = j + 1;
                    continue;
                }
            }
            let l = i + 1 + usize::from(self.s(i + 1) == "constexpr");
            if is_control(k) && self.s(l) == "(" && self.t[l].mate > l && self.t[l].mate < close {
                let h = self.t[l].mate;
                // C++ if/switch and conventional loops may bind a value
                // before testing it. Keep initializer and predicate separate,
                // including omitted for-loop slots.
                let mut test = (l + 1, h);
                let mut initializer = None;
                if matches!(k, "if" | "switch" | "for") {
                    let mut at = l + 1;
                    while at < h {
                        if self.s(at) == ";" {
                            if test.0 == l + 1 {
                                if at > l + 1 {
                                    initializer = Some((l + 1, at));
                                }
                                test.0 = at + 1;
                            } else {
                                test.1 = at;
                                break;
                            }
                        }
                        at = self.next(at);
                    }
                }
                let block = h + 1;
                let end = if self.s(block) == "{" {
                    self.t[block].mate + 1
                } else {
                    (self.statement(block, close) + 1).min(close)
                };
                if let Some(r) = initializer {
                    f.initializers.push((r, end));
                }
                let begin = block + usize::from(self.s(block) == "{");
                let br = Branch {
                    test,
                    truth: true,
                    end,
                    first: begin,
                };
                if begin < end && begin < close {
                    let stop = self.statement(begin, end.min(close));
                    let effect = if stop > begin && !is_control(self.s(begin)) {
                        (begin, stop)
                    } else {
                        (i, h + 1)
                    };
                    self.emit(
                        &f,
                        br,
                        effect,
                        consequence(&self.t[effect.0..effect.1]).unwrap_or("branch"),
                        cpp,
                        out,
                    );
                }
                if k == "if"
                    && self.direct_exit(begin, end.min(close))
                    && self.s(end) != "else"
                    && !matches!(self.s(i.saturating_sub(1)), "else" | ")" | ":")
                {
                    let scope_end = scopes.last().copied().unwrap_or(close);
                    let outer = f
                        .branches
                        .last()
                        .map_or(scope_end, |v| v.end.min(scope_end));
                    if outer > end {
                        f.exits.push(Branch {
                            test,
                            truth: false,
                            first: end,
                            end: outer,
                        })
                    }
                }
                f.branches.push(br);
                i = block;
                continue;
            }
            let h = self.statement(i, close);
            if h <= i {
                i += 1;
                continue;
            }
            let range = (i, h);
            let row = &self.t[i..h];
            // Assigned lambdas have their own declaration, exits and
            // local definitions. Captures do not establish invocation.
            if !self.cj && depth < 3 && self.s(h - 1) == "}" {
                let body = self.t[h - 1].mate;
                if body > i + 2
                    && body < h - 1
                    && body - i <= 96
                    && let Some(capture) =
                        (i + 1..body).find(|&j| self.s(j) == "[" && self.s(j - 1) == "=")
                    && self.t[capture].mate < body
                    && self.s(self.t[capture].mate + 1) == "("
                {
                    let before = out.len();
                    self.body((i, body), body, h - 1, &mut cpp.clone(), out, depth + 1);
                    for p in &mut out[before..] {
                        p.unknown.push("callback-invocation-unconfirmed".into());
                    }
                    i = h + usize::from(self.s(h) == ";");
                    continue;
                }
            }
            // A container mutation in a callback records a possible producer
            // only. The owning call, invocation count and object identity must
            // be established separately before interpreting a count.
            if h - i <= 256 && row.iter().any(|v| v.s == "{") {
                for k in i + 2..h.saturating_sub(1) {
                    if !matches!(self.s(k - 1), "." | "->") || self.s(k + 1) != "(" {
                        continue;
                    }
                    let op = self.s(k).to_ascii_lowercase();
                    if !(op.starts_with("push")
                        || op.starts_with("emplace")
                        || op.starts_with("append")
                        || op.starts_with("insert"))
                    {
                        continue;
                    }
                    let end = self.t[k + 1].mate;
                    if end <= k + 1 || end >= h {
                        continue;
                    }
                    let mut start = k - 2;
                    while start >= i + 2
                        && matches!(self.s(start - 1), "." | "->")
                        && identifier(self.s(start - 2))
                    {
                        start -= 2;
                    }
                    let op_range = (start, end + 1);
                    let before = out.len();
                    self.emit(
                        &f,
                        Branch {
                            test: op_range,
                            truth: true,
                            end,
                            first: start,
                        },
                        op_range,
                        "value",
                        cpp,
                        out,
                    );
                    for pt in &mut out[before..] {
                        pt.unknown.push("callback-cardinality".into());
                        pt.operands.insert(0, self.role((start, k - 1)));
                    }
                }
            }
            if row.last().is_some_and(|t| t.s == ")") {
                self.builder_path(&f, range, &mut builder, cpp, out);
            }
            let case_action = f
                .branches
                .last()
                .is_some_and(|br| self.s(br.test.0.saturating_sub(1)) == "case")
                && self.s(h - 1) == ")"
                && row.iter().any(|t| matches!(t.s, "." | "->"))
                && !row.iter().any(|t| t.s == "=");
            let effect_kind = consequence(row).or_else(|| case_action.then_some("branch"));
            if self.s(h - 1) == ")"
                && (effect_kind.is_none()
                    || !f.branches.is_empty()
                        && matches!(effect_kind, Some("branch" | "value"))
                        && row.iter().any(|t| t.s == ","))
            {
                self.transfer(&f, range, i == open + 1 && h + 1 == close, cpp, out);
            }
            if effect_kind == Some("type") {
                self.write_projection(&f, range, cpp, out)
            }
            if let Some(result) = effect_kind {
                if let Some(br) = f.branches.last().copied() {
                    if i != br.first {
                        self.emit(&f, br, range, result, cpp, out);
                    }
                }
                if result == "return"
                    && (h <= i + 1
                        || h == i + 2
                            && (!identifier(self.s(i + 1))
                                || matches!(self.s(i + 1), "true" | "false" | "nullptr" | "null")))
                {
                    // The effect has already been attached to its actual
                    // controlling condition. The literal itself is not one.
                } else if result == "return" && h > i + 1 {
                    self.emit(
                        &f,
                        Branch {
                            test: (i + 1, (i + 1..h).find(|&j| self.s(j) == "?").unwrap_or(h)),
                            truth: true,
                            end: h,
                            first: i,
                        },
                        range,
                        result,
                        cpp,
                        out,
                    )
                } else if result == "assertion"
                    && self.s(i + 1) == "("
                    && self.t[i + 1].mate > i + 1
                {
                    self.emit(
                        &f,
                        Branch {
                            test: (i + 2, self.t[i + 1].mate),
                            truth: true,
                            end: h,
                            first: i,
                        },
                        range,
                        result,
                        cpp,
                        out,
                    )
                } else if (f.branches.is_empty() || result == "generate") && result != "value" {
                    self.emit(
                        &f,
                        Branch {
                            test: range,
                            truth: true,
                            end: h,
                            first: i,
                        },
                        range,
                        result,
                        cpp,
                        out,
                    )
                }
            }
            if let Some(p) =
                (i + 1..h).find(|&p| matches!(self.s(p), "=" | "{") && identifier(self.s(p - 1)))
            {
                if p + 1 < h && (p < 2 || !matches!(self.s(p - 2), "." | "->" | "::")) {
                    f.defs.insert(self.s(p - 1).into(), (p + 1, h));
                }
                // Preserve structural field stores, nested reads, and
                // nullary results immediately consumed by another call.
                if self.s(p) == "="
                    && p + 1 < h
                    && h - i <= 96
                    && self.s(h - 1) == ")"
                    && !row
                        .iter()
                        .any(|t| matches!(t.s, "?" | "&&" | "||" | "==" | "!=" | "<=" | ">="))
                {
                    let store =
                        p >= i + 3 && matches!(self.s(p - 2), "." | "->") && f.branches.is_empty();
                    let chained = self.t[p + 1..h]
                        .iter()
                        .filter(|t| matches!(t.s, "." | "->"))
                        .count()
                        >= 3;
                    let checked = h == p + 4
                        && self.s(p + 2) == "("
                        && identifier(self.s(p + 1))
                        && h + 3 < close
                        && identifier(self.s(h + 1))
                        && self.s(h + 2) == "("
                        && self.s(h + 3) == self.s(p - 1);
                    if store || ((checked || chained) && effect_kind.is_none()) {
                        self.projection(&f, (p + 1, h), range, cpp, out);
                    }
                }
                let rhs_end = (p + 1..h).find(|&x| self.s(x) == "?").unwrap_or(h);
                if rhs_end < h
                    && p + 1 < rhs_end
                    && self.s(p) == "="
                    && !self.t[p + 1..rhs_end]
                        .iter()
                        .any(|t| matches!(t.s, "(" | "{" | "["))
                    && let Some(colon) = (rhs_end + 1..h).find(|&x| self.s(x) == ":")
                    && colon > rhs_end + 1
                    && colon + 1 < h
                {
                    for (truth, effect) in [(true, (rhs_end + 1, colon)), (false, (colon + 1, h))] {
                        self.emit(
                            &f,
                            Branch {
                                test: (p + 1, rhs_end),
                                truth,
                                end: h,
                                first: i,
                            },
                            effect,
                            "value",
                            cpp,
                            out,
                        );
                    }
                } else if p + 1 < rhs_end
                    && self.t[p + 1..rhs_end]
                        .iter()
                        .any(|v| comparison(v.s) && !matches!(v.s, "<" | ">"))
                {
                    self.emit(
                        &f,
                        Branch {
                            test: (p + 1, rhs_end),
                            truth: true,
                            end: h,
                            first: i,
                        },
                        range,
                        "value",
                        cpp,
                        out,
                    )
                }
            }
            i = h + usize::from(self.s(h) == ";");
        }
    }
    fn directive(&self, i: usize, cpp: &mut Vec<Range>) -> usize {
        let mut h = i + 1;
        while h < self.t.len() && self.t[h].line == self.t[i].line {
            h += 1
        }
        match self.s(i + 1) {
            "if" | "ifdef" | "ifndef" => cpp.push((i, h)),
            "elif" | "else" => {
                if let Some(v) = cpp.last_mut() {
                    *v = (v.0, h)
                }
            }
            "endif" => {
                cpp.pop();
            }
            _ => {}
        }
        h
    }
}
pub fn extract(file: &File, text: &str) -> Vec<Point> {
    let u = Unit {
        src: text,
        t: lex(text),
        cj: file.path.ends_with(".cj") || file.path.ends_with(".ts") || file.path.ends_with(".ets"),
    };
    let mut cpp = vec![];
    let mut out = vec![];
    let mut i = 0;
    while i < u.t.len() {
        if u.s(i) == "#" {
            i = u.directive(i, &mut cpp);
            continue;
        }
        if u.s(i) == "{"
            && u.t[i].mate > i
            && let Some(sig) = u.signature(i)
        {
            let h = u.t[i].mate;
            u.body(sig, i, h, &mut cpp, &mut out, 0);
            i = h + 1;
            continue;
        }
        i += 1
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Vec<Point> {
        let points = extract(
            &File {
                path: "unit.cpp".into(),
                ..File::default()
            },
            text,
        );
        for p in &points {
            for s in [&p.decl, &p.guard, &p.effect]
                .into_iter()
                .chain(&p.controls)
                .chain(p.operands.iter().map(|r| &r.span))
            {
                assert_eq!(&text[s.start..s.end], s.text);
                assert_eq!(text[..s.start].matches('\n').count() + 1, s.line);
            }
        }
        points
    }
    #[test]
    fn branch_roles_and_build_guard_are_distinct_from_the_report() {
        let rows = run(r#"
// 前言
bool Codec::test(Handle* expected, Bytes& data) {
#if ENABLE
 if (expected && expected->size != static_cast<long>(data.parts.size())) {
    auto x = diag.BuildDiagnostic(Error::Wrong);
    sink.ReportDiagnostic(x);
    return false;
 } else { return true; }
#endif
}
"#);
        let p = rows
            .iter()
            .find(|p| p.op == "!=" && p.outcome == "diagnostic-build")
            .unwrap();
        assert_eq!(p.guard.line, 5);
        assert!(p.unknown.iter().any(|s| s == "conversion-domain"));
        assert_eq!(p.operands[0].kind, "declared");
        assert_eq!(p.operands[0].owner, "expected");
        assert_eq!(p.operands[1].kind, "actual");
        assert_eq!(p.operands[1].owner, "data");
        assert!(p.controls.iter().any(|s| s.text == "#if ENABLE"));
        assert!(
            rows.iter().any(|p| p.truth
                && p.op == "!="
                && p.outcome == "diagnostic"
                && p.effect.line == 7)
        );
        assert!(
            rows.iter()
                .any(|p| !p.truth && p.op == "!=" && p.effect.text == "return true")
        );
    }
    #[test]
    fn quoted_syntax_comments_and_overload_names_do_not_create_branches() {
        let rows = run(r##"
 bool Pair::operator==(const Pair& q) const {
   // if (stale < 9) throw Err();
   /* return stale > 9; */
   auto a = R"q("if (stale < 9) {")q";
   return left == q.left && right == q.right;
 }
 "##);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].operands[1].span.text, "q.right");
        assert!(
            rows.iter()
                .all(|p| p.decl.text.contains("operator==") && p.op == "==")
        );
    }
    #[test]
    fn builder_opcode_needs_two_inputs_and_cannot_assert_execution() {
        let rows = run(
            "void compile(Node x, Node lo){auto bad=CreateICmpSLT(x);auto good=CreateICmpSLT(x,lo);}",
        );
        assert_eq!(rows.iter().filter(|p| p.op == "<").count(), 1);
        let p = rows.iter().find(|p| p.op == "<").unwrap();
        assert_eq!(p.stage, "generation");
        assert_eq!(p.operands[1].span.text, "lo");
        assert!(p.unknown.iter().any(|s| s == "generated-target-unobserved"));
    }
    #[test]
    fn distinguish_true_and_false_in_an_unbraced_branch() {
        let rows = run("int choose(int n){if(n < 0) return 0; else return n;}");
        assert!(
            rows.iter()
                .any(|p| p.op == "<" && p.truth && p.effect.text == "return 0")
        );
        assert!(
            rows.iter()
                .any(|p| p.op == "<" && !p.truth && p.effect.text == "return n")
        );
    }

    #[test]
    fn conditional_builder_requires_block_identity() {
        let source = r#"
        void build(Value n, Value lo, Value hi) {
            auto a=BuildICmpSLT(n,lo);
            auto b=BuildICmpUGE(n,hi);
            auto bad=BuildOr(a,b);
            CreateCondBr(bad,fail,ok);
            SetInsertPoint(fail);
            CreateException();
            SetInsertPoint(other);
            CreateException();
        }
        "#;
        let rows = run(source);
        let paths = rows
            .iter()
            .filter(|p| p.unknown.iter().any(|s| s == "builder-path-conditional"))
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].op, "<");
        assert_eq!(paths[1].op, ">=");
        assert_eq!(paths[1].effect.line, 8);
        assert!(paths[1].controls.iter().any(|c| c.line == 6));
    }
    #[test]
    fn separate_receiver_writes_in_callbacks() {
        let rows = run(
            "void save(){apply([&](){a->marks.push_back(x);},[&](){a->values.emplace_back(y);});}",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].operands[0].span.text, "a->marks");
        assert_eq!(rows[1].operands[0].span.text, "a->values");
    }

    #[test]
    fn case_projection_and_early_exit() {
        let rows = run(
            "int test(int tag){if(!ready) return 0; switch(tag){case Kind::OPEN: {obj.start(x);return 1;} case Kind::END: return 2;} }",
        );
        let point = rows
            .iter()
            .find(|p| p.guard.text == "Kind::OPEN" && p.effect.text == "obj.start(x)")
            .unwrap();
        assert!(point.controls.iter().any(|c| c.text == "!ready"));
        assert!(point.unknown.iter().any(|s| s == "preceding-branch-failed"));
        assert!(
            !rows
                .iter()
                .any(|p| p.guard.text == "Kind::OPEN" && p.effect.text == "return 2")
        );
    }
    #[test]
    fn joint_availability_retains_both_slots() {
        let rows =
            run("void test(){if(src && ptr){dest = ptr;}else if(src && copy){dest = copy;}}");
        let p = rows.iter().find(|p| p.guard.text == "src && copy").unwrap();
        assert_eq!(p.operands.len(), 2);
        assert_eq!(p.operands[1].span.text, "copy");
        assert!(p.controls.iter().any(|s| s.text == "src && ptr"));
    }

    #[test]
    fn ternary_arms_have_opposite_direction() {
        let rows = run("void test(){int v = x >= n ? 4 : 7;}");
        assert!(
            rows.iter()
                .any(|p| p.truth && p.effect.text == "4" && p.op == ">=")
        );
        assert!(
            rows.iter()
                .any(|p| !p.truth && p.effect.text == "7" && p.op == ">=")
        );
    }

    #[test]
    fn iterator_and_derived_argument_are_kept_in_order() {
        let rows = run(
            "void emit(Grid g){for(auto& axis : axes){auto count=make(g.width());consume(count,axis);}}",
        );
        let p = rows.iter().find(|p| p.outcome == "call").unwrap();
        assert_eq!(p.guard.text, "make(g.width())");
        assert_eq!(p.operands[0].span.text, "count");
        assert_eq!(p.operands[1].span.text, "axis");
        assert_eq!(p.effect.text, "consume(count,axis)");
        assert!(p.controls.iter().any(|c| c.text == "auto& axis : axes"));
        assert!(p.unknown.iter().any(|s| s == "call-binding-required"));
    }
    #[test]
    fn write_with_conditional_projection_and_previous_exit() {
        let rows = run(
            "void adapt(){if(!ok){diag.ReportError(e);return;} result.SetType({make(test<Ref>(input) ? input.item() : input),mode});}",
        );
        let selected = rows
            .iter()
            .filter(|p| p.guard.text == "test<Ref>(input)")
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 2);
        assert!(selected[0].truth);
        assert!(!selected[1].truth);
        assert_eq!(selected[0].operands[0].kind, "template");
        assert_eq!(selected[0].operands[0].span.text, "Ref");
        assert_eq!(selected[0].operands[1].span.text, "input");
        assert_eq!(selected[0].operands[2].span.text, "input.item()");
        assert_eq!(selected[1].operands[2].span.text, "input");
        assert!(selected[0].controls.iter().any(|c| c.text == "!ok"));
    }
    #[test]
    fn no_transfer_through_intervening_reassignment() {
        let rows = run("void send(){auto arg=make(x.payload());arg=other;consume(arg,tag);}");
        assert!(!rows.iter().any(|p| p.outcome == "call"));
        let rows = run("void forward(Arg arg){consume(arg);}");
        assert_eq!(rows[0].outcome, "call");
        assert_eq!(rows[0].operands[0].span.text, "arg");
    }

    #[test]
    fn initializer_and_projection_are_not_boolean_checks() {
        let rows =
            run("Node(Element child, int n) : Base(kind), count(n) { obj->data = pack(child); }");
        assert!(rows.iter().any(|p| p.decl.text.starts_with("Node(")
            && p.effect.text == "count(n)"
            && p.operands[0].span.text == "n"));
        assert!(rows.iter().any(|p| p.op == "projection"
            && p.guard.text == "pack(child)"
            && p.effect.text == "obj->data = pack(child)"));
    }
    #[test]
    fn lambda_init_and_iteration_have_local_scope() {
        let rows = run(
            "void visit(){auto handler = [&](Value v) { if (auto p = unwrap(v); p && p->ok()) { handle(p); } }; for (int i = pos; i < n; ++i) { if(skip(i)) continue; if(bad(i)) return false; } return done();}",
        );
        let cb = rows
            .iter()
            .find(|p| p.effect.text == "handle(p)" && p.guard.text == "p->ok()")
            .unwrap();
        assert!(cb.controls.iter().any(|s| s.text == "auto p = unwrap(v)"));
        assert!(
            cb.unknown
                .iter()
                .any(|s| s == "callback-invocation-unconfirmed")
        );
        let body = rows.iter().find(|p| p.guard.text == "bad(i)").unwrap();
        for c in ["int i = pos", "i < n", "skip(i)"] {
            assert!(body.controls.iter().any(|s| s.text == c));
        }
        assert!(
            rows.iter()
                .find(|p| p.guard.text == "done()")
                .unwrap()
                .controls
                .is_empty()
        );
    }
    #[test]
    fn conditional_and_aggregate_argument_sites() {
        let rows = run(
            "void send(){dispatch(ok ? *p : fallback, args); prepare(ctx, {obj, tag}); emitter.consume(obj);}",
        );
        let calls: Vec<_> = rows.iter().filter(|p| p.outcome == "call").collect();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0].operands[0].span.text, "ok ? *p : fallback");
        assert_eq!(calls[1].operands[1].span.text, "{obj, tag}");
        assert_eq!(calls[2].operands[0].span.text, "obj");
    }

    #[test]
    fn guarded_invocations_preserve_slots_and_controls() {
        let p = run(
            "void dispatch(){switch(mode){case Flush: ok = submit(*ctx, src, cast<Node>(arg)); break;} if(ready){ writer.put(dst, values); } }",
        );
        let calls: Vec<_> = p.iter().filter(|p| p.outcome == "call").collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].guard.text, "submit(*ctx, src, cast<Node>(arg))");
        assert_eq!(calls[0].operands[1].span.text, "src");
        assert!(calls[0].controls.iter().any(|s| s.text == "Flush"));
        assert!(
            calls[0]
                .unknown
                .iter()
                .any(|s| s == "switch-fallthrough-unchecked")
        );
        assert!(calls[1].controls.iter().any(|s| s.text == "ready"));
        assert_eq!(calls[1].operands[0].span.text, "dst");
        assert!(
            calls
                .iter()
                .all(|p| p.unknown.iter().any(|s| s == "call-binding-required"))
        );
        assert!(
            !run("void f(){if(go){x.put(convert<A,B>(arg), values);}}")
                .iter()
                .any(|p| p.outcome == "call")
        );
    }

    #[test]
    fn conditional_report_inputs_are_not_extra_guards() {
        let p = run(
            "void run(){bool ignore=owner.locked() || owner.busy(); if(!ignore){if(!ready()){if(!log.seen()){ note(); } log.ReportDiag();}}}",
        );
        let point = p
            .iter()
            .find(|p| p.guard.text == "!ready()" && p.effect.text == "log.ReportDiag()")
            .unwrap();
        assert!(
            point
                .operands
                .iter()
                .any(|v| v.kind == "receiver" && v.span.text == "log")
        );
        assert!(
            point
                .operands
                .iter()
                .any(|v| v.kind == "control-input" && v.span.text == "ignore")
        );
        assert!(!point.controls.iter().any(|c| c.text.contains("seen")));
    }
    #[test]
    fn selector_domain_requires_same_discriminant() {
        let code = "void run(){assert(kind == A || kind == B);int from=kind == A ? 1 : 2;for(int n=from;n<end;n++){if(!ready()){log.ReportDiag();}}}";
        let matched = |s: &str| {
            run(s).iter().any(|p| {
                p.operands
                    .iter()
                    .any(|r| r.kind == "selector-domain" && r.span.text == "kind == A || kind == B")
            })
        };
        assert!(matched(code));
        assert!(!matched(&code.replace("from=kind", "from=other")));
    }
}
