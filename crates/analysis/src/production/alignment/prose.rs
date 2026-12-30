//! S14 source-side role extraction. All positions refer to the original UTF-8,
//! including roles inherited from a list, table, title or previous sentence.
use super::*;

#[derive(Clone, Copy)]
struct Part<'a> {
    s: &'a str,
    pos: usize,
    line: usize,
}
impl<'a> Part<'a> {
    fn sub(self, s: &'a str) -> Self {
        // s is always a subslice of self.s (including for repeated words).
        let pos = self.pos + (s.as_ptr() as usize - self.s.as_ptr() as usize);
        Self {
            s,
            pos,
            line: self.line,
        }
    }
    fn cut(self, start: usize, end: usize) -> Self {
        self.sub(self.s[start..end].trim())
    }
    fn span(self) -> Span {
        Span {
            start: self.pos,
            end: self.pos + self.s.len(),
            line: self.line,
            text: self.s.into(),
        }
    }
    fn first(self, words: &[&str]) -> Option<Self> {
        words
            .iter()
            .filter_map(|w| self.s.find(w).map(|i| (i, w.len())))
            .min_by_key(|&(i, n)| (i, usize::MAX - n))
            .map(|(i, n)| self.cut(i, i + n))
    }
    fn has(self, words: &[&str]) -> bool {
        words.iter().any(|w| self.s.contains(w))
    }
    fn classify(self, classes: &[(&'static str, &[&str])]) -> Option<(&'static str, Self)> {
        classes
            .iter()
            .find_map(|(kind, patterns)| self.first(patterns).map(|p| (*kind, p)))
    }
    fn ids(self) -> impl Iterator<Item = Self> {
        self.s
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|s| s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
            .map(move |s| self.sub(s))
    }
    fn subject(self) -> Option<Self> {
        let predicate = self.first(&[
            "必须",
            "应该",
            "禁止",
            "只能",
            "仅可",
            "仅允许",
            "仅限",
            "不能",
            "不得",
            "要求",
            "应当",
            "不允许",
            "允许",
            "可以",
            "均为",
            "的类型是",
            " must ",
            " shall ",
            " may ",
        ]);
        let lead = self.cut(0, predicate.map_or(self.s.len(), |x| x.pos - self.pos));
        // Ignore local examples and bound variable names while selecting a
        // concept. Keep those tokens as lexical evidence in arguments().
        let named = |id: &Part<'_>| {
            let left = lead.s[..id.pos - lead.pos].trim_end_matches(['`', ' ']);
            id.s.len() > 1
                && !["The", "When", "Unless", "If", "An", "In"].contains(&id.s)
                && ![
                    "变量",
                    "局部变量",
                    "示例",
                    "例如",
                    "比如",
                    "实例",
                    "例子",
                    "形参",
                    "实参",
                    "参数名",
                    "标识符",
                    "名为",
                ]
                .iter()
                .any(|label| left.ends_with(label))
        };
        if let Some(id) = lead
            .ids()
            .filter(named)
            .find(|id| id.s.starts_with(|c: char| c.is_ascii_uppercase()))
        {
            return Some(id);
        }
        if let Some(id) = lead
            .ids()
            .filter(named)
            .find(|id| lead.s.contains(&format!("`{}`", id.s)))
        {
            return Some(id);
        }
        if lead.s.contains('`') {
            return None;
        }
        predicate?;
        let name = lead
            .s
            .rsplit(['，', '：', '、', ',', ' '])
            .next()?
            .trim_matches(['`', '*']);
        (!name.is_empty()
            && name.chars().count() <= 24
            && ![
                "它",
                "其",
                "该",
                "则",
                "也",
                "都",
                "并且",
                "且",
                "但",
                "它们的类型",
                "类型",
                "所有",
            ]
            .contains(&name))
        .then(|| self.sub(name))
    }
}
fn role(kind: &str, p: Part<'_>, owner: &str, unit: &str) -> Role {
    Role {
        kind: kind.into(),
        span: p.span(),
        owner: owner.into(),
        unit: unit.into(),
    }
}

const ACTIONS: &[(&str, &[&str])] = &[
    ("return", &["返回类型", "返回值", "return type", "returns "]),
    ("argument", &["实参", "传递", "argument"]),
    ("parameter", &["形参", "参数类型", "泛型参数", "parameter"]),
    ("capture", &["捕获", "capture"]),
    (
        "visibility",
        &[
            "遮盖",
            "可见性",
            "可见范围",
            "作用域",
            "shadow",
            "visibility",
            "scope",
        ],
    ),
    ("overload", &["重载", "overload"]),
    (
        "identity",
        &[
            "不同的类型",
            "类型相同",
            "同一类型",
            "不同类型",
            "类型的一部分",
            "same type",
            "different types",
        ],
    ),
    (
        "constraint",
        &["满足", "约束", "限定", "satisfies", "constraint"],
    ),
    ("range", &[" 至 ", "\\sim", "范围", "range"]),
    ("index", &["索引", "下标", "越界", "index", "subscript"]),
    (
        "length",
        &["长度", "个数", "数量", "大小", "length", "count", "size"],
    ),
    (
        "construct",
        &["构造", "创建", "实例化", "初始化", "construct", "initiali"],
    ),
    ("literal", &["字面量", "literal"]),
    (
        "convert",
        &["转换", "转换为", "映射", "convert", "conversion"],
    ),
    ("assign", &["赋值", "修改", "写入", "assign", "modify"]),
    ("throw", &["抛出", "异常", "throw", "exception"]),
    (
        "compare",
        &[
            "比较", "一致", "相等", "相同", "大于", "小于", "equal", "compare",
        ],
    ),
    (
        "declare",
        &["声明", "定义", "声明为", "称为", "declare", "define"],
    ),
    ("type", &["类型", "推导", "type", "infer"]),
    ("invoke", &["调用", "call", "invoke"]),
    ("access", &["访问", "读取", "access", "read"]),
];
const MODES: &[(&str, &[&str])] = &[
    (
        "forbid",
        &[
            "不得",
            "禁止",
            "不应",
            "不允许",
            "不可以",
            "不支持",
            "不能",
            "无法",
            "不可",
            "must not",
            "shall not",
            "forbidden",
            "cannot",
        ],
    ),
    (
        "must",
        &[
            "必须",
            "应当",
            "应该",
            "只能",
            "仅可",
            "仅允许",
            "仅限",
            "需要",
            "要求",
            "仅能",
            "有且仅有",
            "仅当",
            "均为",
            "must",
            "shall",
            "required",
        ],
    ),
    ("may", &["可以", "允许", "支持", "可选", "may ", "allowed"]),
];
const OPS: &[(&str, &[&str])] = &[
    (
        ">=",
        &[
            "大于或等于",
            "大于等于",
            "不小于",
            "不少于",
            "至少",
            ">=",
            "≥",
            "at least",
            "greater than or equal",
        ],
    ),
    (
        "<=",
        &[
            "小于或等于",
            "小于等于",
            "不大于",
            "不超过",
            "至多",
            "<=",
            "≤",
            "at most",
            "less than or equal",
        ],
    ),
    (
        "!=",
        &[
            "不一致",
            "不相等",
            "不等于",
            "不相同",
            "不同",
            "不等",
            "!=",
            "≠",
            "unequal",
            "not equal",
            "different",
        ],
    ),
    (
        "==",
        &[
            "一致",
            "相等",
            "等于",
            "相同",
            "等同",
            "相匹配",
            "==",
            "equal",
            "match",
            "same",
        ],
    ),
    (
        ">",
        &[
            "大于",
            "多于",
            "超过",
            "正数",
            "greater than",
            "more than",
            " > ",
        ],
    ),
    (
        "<",
        &[
            "小于",
            "少于",
            "低于",
            "负数",
            "less than",
            "negative",
            " < ",
        ],
    ),
    (
        "in",
        &[
            "属于", " 至 ", "\\sim", "范围", "之一", "包括", "包含", "区间", "one of", "range",
        ],
    ),
    (
        "is",
        &[
            "满足",
            "必须为",
            "必须是",
            "只能是",
            "均为",
            "的类型是",
            "must be",
            "satisfies",
        ],
    ),
];
const STAGES: &[(&str, &[&str])] = &[
    ("runtime", &["运行时", "运行期间", "runtime", "run-time"]),
    (
        "generation",
        &["代码生成", "生成代码", "生成阶段", "code generation"],
    ),
    (
        "analysis",
        &["静态分析", "数据流分析", "静态推导", "static analysis"],
    ),
    (
        "typecheck",
        &[
            "类型检查",
            "类型推断",
            "类型推导",
            "type check",
            "type inference",
        ],
    ),
    (
        "parse",
        &[
            "解析阶段",
            "语法分析",
            "词法分析",
            "parsing",
            "lexical analysis",
        ],
    ),
    (
        "compile",
        &[
            "编译期间",
            "编译期",
            "编译时",
            "编译错误",
            "编译报错",
            "compile time",
            "compile-time",
        ],
    ),
];
const EFFECTS: &[(&str, &[&str])] = &[
    (
        "diagnostic",
        &[
            "报错",
            "编译失败",
            "编译错误",
            "编译器错误",
            "给出错误",
            "警告",
            "compile-time error",
            "compilation fails",
            "diagnostic",
        ],
    ),
    (
        "throw",
        &[
            "抛出",
            "引发异常",
            "运行时异常",
            "throws",
            "throw ",
            "exception is thrown",
        ],
    ),
    ("return", &["返回", "returns "]),
    ("type", &["类型", "type"]),
    ("value", &["得到", "赋值", "值", "value"]),
];
const COND: &[&str] = &[
    "当且仅当",
    "仅当",
    "如果",
    "若",
    "当",
    "只要",
    "如无",
    "假如",
    "一旦",
    "在满足",
    "在下列",
    "unless ",
    "if ",
    "If ",
    "when ",
    "When ",
    "only if ",
];
const EXCEPT: &[&str] = &[
    "例外",
    "除外",
    "除非",
    "除去",
    "不包括",
    "不适用",
    "except ",
    "unless ",
];
const OPERANDS: &[(&str, &str, &[&str])] = &[
    ("index", "index", &["索引", "下标", "index", "subscript"]),
    ("element", "type", &["元素类型", "element type"]),
    (
        "parameter",
        "type",
        &[
            "参数类型",
            "形参",
            "类型变元",
            "类型实参",
            "泛型参数",
            "parameter",
        ],
    ),
    ("argument", "", &["实参", "argument"]),
    ("return", "type", &["返回类型", "return type"]),
    ("field", "", &["字段", "成员变量", "field"]),
    ("limit", "bytes", &["字节数", "字节", "bytes"]),
    ("limit", "dimension", &["维度", "维数", "dimension"]),
    ("limit", "count", &["个数", "数量", "count"]),
    (
        "quantifier",
        "",
        &[
            "全部", "所有", "每个", "任意", "均", "都", "两者", "两个", "至少", "至多", "存在",
            "任何", "各个", "each ", "every ", "all ", "any ",
        ],
    ),
    (
        "negation",
        "",
        &[
            "并非", "不", "无", "禁止", "非", "未", "不得", "not ", "no ", "never ",
        ],
    ),
    ("disjunction", "", &["或", "或者", " or "]),
    ("conjunction", "", &["同时", "且", "并且", "以及", " and "]),
];
// Commas in inline type applications or parenthesized expressions do
// not close the antecedent. Coordinated guards share their consequent.
fn guard_end(s: &str) -> usize {
    let mut code = false;
    let mut nesting = 0usize;
    for (at, ch) in s.char_indices() {
        match ch {
            '`' => code = !code,
            _ if code => continue,
            '(' | '（' | '[' | '{' => nesting += 1,
            ')' | '）' | ']' | '}' => nesting = nesting.saturating_sub(1),
            '，' | ',' | '；' | ';' | '则' if nesting == 0 => {
                let tail = s[at + ch.len_utf8()..].trim_start();
                if ["或", "且", "或者", "并且", "and ", "or "]
                    .iter()
                    .any(|key| tail.starts_with(key))
                {
                    continue;
                }
                return at;
            }
            _ => {}
        }
    }
    s.len()
}

fn details(d: &mut Duty, p: Part<'_>) {
    for (k, words) in [
        ("literal", &["字面量", "literal"][..]),
        ("expression", &["表达式", "expression"][..]),
        ("modifier", &["修饰", "标记", "marked with"][..]),
    ] {
        if let Some(word) = p.first(words) {
            let pre = p.sub(&p.s[..word.pos - p.pos]);
            let anchor = if k == "expression" {
                let suffix = pre.s.rsplit(['，', '。', '（', '是']).next().unwrap_or("");
                p.cut(
                    word.pos - p.pos - suffix.len(),
                    word.pos - p.pos + word.s.len(),
                )
            } else if k == "modifier" {
                let Some(id) = pre.ids().last() else { continue };
                id
            } else {
                word
            };
            d.roles.push(role(k, anchor, &d.subject, ""));
        }
    }
    if let Some(start) = p.first(&["从", "starting at "]) {
        let offset = start.pos - p.pos;
        if let Some(end) = p.s[offset..].find("开始") {
            d.roles.push(role(
                "origin",
                p.cut(offset, offset + end + "开始".len()),
                &d.subject,
                "",
            ));
        }
    }
    if let Some(start) = p.first(&["仅可作为", "仅限于", "只能作为", "仅允许作为", "only as "])
    {
        let list = &p.s[start.pos - p.pos + start.s.len()..];
        for item in list
            .split(['和', '或', '、'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            d.roles.push(role("allowed", p.sub(item), &d.subject, ""));
        }
    }
    if let Some(start) = p.first(&["传递时", "传入时", "传递为", "passed as "]) {
        d.roles.push(role(
            "transfer",
            p.cut(start.pos - p.pos, p.s.len()),
            &d.subject,
            "",
        ));
    }
    if let Some(end) = d
        .conditions
        .last()
        .map(|s| s.end)
        .filter(|x| *x >= p.pos && *x < p.pos + p.s.len())
    {
        let consequence = p.sub(p.s[end - p.pos..].trim_start_matches([' ', ',', '，', '则']));
        if !consequence.s.is_empty() {
            d.roles.push(role("result", consequence, &d.subject, ""))
        }
    }
}

fn arguments(d: &mut Duty, p: Part<'_>) {
    let owner = &d.subject;
    for &(kind, unit, words) in OPERANDS {
        if let Some(x) = p.first(words) {
            if kind == "conjunction" && x.pos == p.pos {
                continue;
            }
            if matches!(kind, "conjunction" | "disjunction" | "negation")
                && d.roles.iter().any(|r| {
                    r.kind == "operator" && r.span.start <= x.pos && r.span.end >= x.pos + x.s.len()
                })
            {
                continue;
            }
            d.roles.push(role(kind, x, owner, unit));
        }
    }
    for word in ["长度", "length"] {
        for (i, _) in p.s.match_indices(word) {
            let pre = p.cut(0, i);
            let local = pre
                .s
                .rsplit(['，', '。', ',', '与', '和'])
                .next()
                .unwrap_or("");
            let actual = local.contains("提供")
                || local.contains("实际")
                || local.contains("supplied")
                || local.contains("actual");
            let field = p.cut(i, i + word.len());
            let k = if p.has(&["索引", "下标", "index"]) {
                "limit"
            } else if actual {
                "actual"
            } else {
                "declared"
            };
            d.roles.push(role(
                k,
                field,
                if k == "actual" { local.trim() } else { owner },
                "count",
            ));
        }
    }
    for id in p.ids() {
        if id.s.len() > 1 && !d.terms.iter().any(|s| s == id.s) {
            d.terms.push(id.s.into())
        }
        if id.s.as_bytes()[0].is_ascii_uppercase() && id.s != d.subject {
            let value = id.pos > p.pos && p.s.as_bytes()[id.pos - p.pos - 1] == b'$';
            let qualifier = d
                .roles
                .iter()
                .any(|r| r.kind == "actual" && r.span.start >= id.pos && r.owner.contains(id.s));
            d.roles.push(role(
                if value {
                    "value"
                } else if qualifier {
                    "owner"
                } else {
                    "type"
                },
                id,
                owner,
                if value { "count" } else { "type" },
            ))
        }
    }
    // A signed interval written as both formula and prose supplies one
    // pair of numeric bounds. Do not bind exponent bits as further operands.
    if let Some((before, after)) = p.s.split_once(" 至 ") {
        let left = before
            .rsplit(|c: char| !c.is_ascii_digit() && c != '-')
            .next()
            .unwrap_or("");
        let right = after
            .split(|c: char| !c.is_ascii_digit() && c != '-')
            .next()
            .unwrap_or("");
        if left.parse::<i128>().is_ok() && right.parse::<i128>().is_ok() {
            for value in [left, right] {
                d.roles.push(role("value", p.sub(value), owner, ""))
            }
            return;
        }
    }
    let mut start = None;
    for (i, b) in p.s.bytes().chain([0]).enumerate() {
        if b.is_ascii_digit() {
            if start.is_none() {
                start = Some(i)
            }
        } else if let Some(a) = start.take() {
            if a > 0 && p.s.as_bytes()[a - 1].is_ascii_alphabetic() {
                continue;
            }
            if a == 0 && p.s[i..].starts_with(". ") {
                continue;
            }
            let signed = a > 0 && p.s.as_bytes()[a - 1] == b'-';
            d.roles
                .push(role("value", p.cut(a - usize::from(signed), i), owner, ""));
        }
    }
}

fn clause<'a>(
    sentence: Part<'a>,
    context: &[Part<'a>],
    inherited: Option<Part<'a>>,
    out: &mut Vec<Duty>,
) {
    if sentence.s.is_empty()
        || [
            "比如",
            "举例",
            "下例",
            "示例",
            "For example",
            "Example:",
            "注：",
            "注:",
            "例如",
            "如图",
        ]
        .iter()
        .any(|prefix| sentence.s.starts_with(prefix))
    {
        return;
    }
    let current = sentence
        .subject()
        .or(inherited)
        .or_else(|| context.iter().rev().find_map(|p| p.subject()))
        .or_else(|| {
            context
                .iter()
                .rev()
                .copied()
                .find(|p| !p.s.ends_with(['：', ':']) && !p.s.starts_with('|'))
        });
    let mut base = Duty {
        span: sentence.span(),
        subject: current.map_or("", |p| p.s).into(),
        ..Duty::default()
    };
    if let Some(subject) = current {
        base.roles.push(role("subject", subject, &base.subject, ""));
        base.terms.push(subject.s.into());
    } else {
        base.unknown.push("subject not bound".into());
    }
    for &p in context {
        base.roles.push(role("scope", p, "", ""));
        for id in p
            .ids()
            .filter(|x| x.s.len() > 1 && x.s.starts_with(|c: char| c.is_ascii_uppercase()))
        {
            if !base.terms.iter().any(|s| s == id.s) {
                base.terms.push(id.s.into())
            }
        }
    }
    for word in ["称为", "定义为", "是指", "表示", "denotes ", "defined as "] {
        if let Some(x) = sentence.first(&[word]) {
            base.roles.push(role("definition", x, &base.subject, ""));
            break;
        }
    }
    for (index, _) in sentence.s.match_indices("](") {
        if let (Some(a), Some(b)) = (
            sentence.s[..index].rfind('['),
            sentence.s[index..].find(')'),
        ) {
            base.roles.push(role(
                "reference",
                sentence.cut(a, index + b + 1),
                &base.subject,
                "",
            ));
        }
    }
    let mut body = sentence;
    // Circumfix 除…外 and 除…以外, including a leading exception.
    // Require a clause boundary so 除法 and 排除 do not act as negations.
    let circumfix = sentence.s.match_indices('除').find_map(|(i, _)| {
        let before = sentence.s[..i].trim_end();
        if !(before.is_empty() || before.ends_with(['，', ',', '；', ';'])) {
            return None;
        }
        let end = sentence.s[i..]
            .find(['，', ',', '；', ';'])
            .map_or(sentence.s.len(), |k| i + k);
        let token = sentence.cut(i, end);
        (token.s.ends_with('外') && token.s.chars().count() > 2).then_some(token)
    });
    if let Some(ex) = sentence.first(EXCEPT).or(circumfix) {
        let i = ex.pos - sentence.pos;
        let start = sentence.s[..i]
            .rfind(['，', ',', '；', ';'])
            .map_or(0, |at| {
                at + sentence.s[at..].chars().next().unwrap().len_utf8()
            });
        let end = if ex.s == "除外" {
            i + ex.s.len()
        } else {
            sentence.s[i..]
                .find(['，', ',', '；', ';'])
                .map_or(sentence.s.len(), |k| i + k)
        };
        let except = sentence.cut(start, end);
        base.exceptions.push(except.span());
        base.roles
            .push(role("exception", except, &base.subject, ""));
        if start == 0 && end < sentence.s.len() {
            body = sentence.cut(end, sentence.s.len());
        } else if start > 0 && end == sentence.s.len() {
            body = sentence.cut(0, start);
        } else {
            base.unknown.push("exception scope unresolved".into());
        }
    }
    if let Some(cond) = body.first(COND) {
        let i = cond.pos - body.pos;
        let split = i + guard_end(&body.s[i..]);
        let premise = body.cut(i, split);
        base.conditions.push(premise.span());
        base.roles.push(role("condition", cond, &base.subject, ""));
        if split < body.s.len() {
            if let Some(tail) = body.s[split..].find('则') {
                let a = split + tail;
                if !body.s[split..a].contains("否则")
                    && !body.s[split..a].ends_with('否')
                    && a > split + 3
                {
                    base.conditions.push(body.cut(split, a).span());
                }
            }
        } else {
            base.unknown.push("condition boundary unresolved".into());
        }
    }
    let otherwise = body.first(&["否则", "otherwise"]);
    let mut remainder = None;
    let mut violation = None;
    if let Some(token) = otherwise {
        let at = token.pos - body.pos;
        let tail = body.cut(at, body.s.len());
        body = body.cut(0, at);
        if body.classify(MODES).is_some() && !body.has(&["报错", "抛出", "diagnostic", "error"])
        {
            violation = Some(tail);
        } else {
            remainder = Some(tail);
        }
    }
    let mut cuts = vec![0];
    for word in [
        "，且",
        "，并且",
        "，但",
        "，而",
        "，或必须",
        "，也必须",
        "，不能",
        "，必须",
        "，不允许",
        "，参数传递时",
        "，或不得",
        " and must ",
        " but ",
        " and shall ",
    ] {
        for (i, _) in body.s.match_indices(word) {
            let sep = i + if word.starts_with('，') {
                "，".len()
            } else {
                1
            };
            if !base.conditions.iter().any(|s| s.end >= body.pos + i) {
                cuts.push(sep)
            }
        }
    }
    cuts.push(body.s.len());
    cuts.sort_unstable();
    cuts.dedup();
    let mut first = None;
    for range in cuts.windows(2) {
        let p = body.cut(range[0], range[1]);
        if p.s.is_empty() {
            continue;
        }
        let mut d = base.clone();
        d.roles.push(role("conclusion", p, &d.subject, ""));
        let (mode, modal) = p.classify(MODES).unwrap_or(("assert", p));
        d.modality = mode.into();
        if mode != "assert" {
            d.roles.push(role("modality", modal, &d.subject, ""))
        }
        let action = p.classify(ACTIONS).or_else(|| body.classify(ACTIONS));
        let op = p.classify(OPS);
        if action.is_none()
            && op.is_none()
            && mode == "assert"
            && base.conditions.is_empty()
            && p.classify(EFFECTS).is_none()
            && base.exceptions.is_empty()
            && !p.has(&["是", "满足", "叫作", "应", "定义为", "称为", "表示"])
        {
            continue;
        }
        let (action, anchor) = action.unwrap_or(("predicate", p));
        d.action = action.into();
        d.roles.push(role("action", anchor, &d.subject, ""));
        if let Some((op, marker)) = op {
            d.op = op.into();
            d.roles.push(role("operator", marker, &d.subject, ""));
        } else {
            d.op = "bool".into()
        }
        let src = violation.unwrap_or(p);
        if let Some(v) = violation {
            d.roles.push(role("violation", v, &d.subject, ""));
        }
        if let Some((outcome, x)) = src.classify(EFFECTS) {
            d.outcome = outcome.into();
            d.roles.push(role("outcome", x, &d.subject, ""));
        } else {
            d.outcome = "unknown".into();
        }
        if let Some((stage, x)) = src.classify(STAGES).or_else(|| p.classify(STAGES)) {
            d.stage = stage.into();
            d.roles.push(role("stage", x, &d.subject, ""));
        } else {
            d.stage = "unknown".into();
        }
        if range[0] != 0 {
            if let Some(initial) = &first {
                let previous: &Duty = initial;
                d.roles
                    .push(role("context", body.cut(0, range[0]), &d.subject, ""));
                for r in &previous.roles {
                    if (r.kind == "declared" && p.has(&["与", "和", "其", "match"]))
                        || (r.kind == "parameter"
                            && p.has(&["实参", "传递", "返回", "argument", "return"]))
                    {
                        d.roles.push(r.clone());
                    }
                }
                for term in &previous.terms {
                    if !d.terms.contains(term) {
                        d.terms.push(term.clone())
                    }
                }
            }
        }
        arguments(&mut d, p);
        details(&mut d, p);
        if first.is_none() {
            first = Some(d.clone());
        }
        out.push(d)
    }
    if let (Some(tail), Some(mut d)) = (remainder, first) {
        d.roles
            .retain(|r| !matches!(r.kind.as_str(), "stage" | "outcome" | "result"));
        d.roles.push(role("result", tail, &d.subject, ""));
        if let Some((stage, x)) = tail.classify(STAGES) {
            d.stage = stage.into();
            d.roles.push(role("stage", x, &d.subject, ""))
        } else {
            d.stage = "unknown".into()
        }
        if let Some((outcome, x)) = tail.classify(EFFECTS) {
            d.outcome = outcome.into();
            d.roles.push(role("outcome", x, &d.subject, ""))
        } else {
            d.outcome = "unknown".into()
        }
        d.roles.push(role("otherwise", tail, &d.subject, ""));
        if d.conditions.len() < 2 {
            d.unknown
                .push("alternative guard requires resolution".into())
        }
        out.push(d)
    }
}

/// Select an addressable alternative without stripping inherited evidence.
/// A shared failure suffix belongs to all conjuncts and is not an alternative.
/// The sentence is still the source of interpretation for every arm.
pub(super) fn arm_span(d: &Duty, siblings: &[Duty]) -> Option<Span> {
    let alternate = siblings.iter().any(|s| {
        s.span == d.span
            && s.subject == d.subject
            && (s.modality != d.modality
                || s.roles.iter().any(|r| r.kind == "otherwise")
                    != d.roles.iter().any(|r| r.kind == "otherwise"))
    });
    if !alternate || d.roles.iter().any(|r| r.kind == "violation") {
        return None;
    }
    let branch = d
        .roles
        .iter()
        .find(|r| r.kind == "otherwise")
        .or_else(|| d.roles.iter().find(|r| r.kind == "conclusion"))?;
    let a = &branch.span;
    (d.span.start <= a.start
        && a.end <= d.span.end
        && a != &d.span
        && a.start < a.end
        && d.span
            .text
            .get(a.start - d.span.start..a.end - d.span.start)
            == Some(a.text.as_str()))
    .then(|| a.clone())
}

fn list_item(s: &str) -> bool {
    let tail = s.trim_start_matches(|c: char| c.is_ascii_digit());
    ["- ", "+ ", "* "].iter().any(|w| s.starts_with(w))
        || tail.len() < s.len() && tail.starts_with(". ")
}

/// The primary text is kept separate from translation and example blocks.
/// IO and revision identities are supplied by the parent S14 production task.
pub fn extract(_file: &File, text: &str) -> Vec<Duty> {
    let mut headings: Vec<(usize, Part<'_>)> = vec![];
    let mut list = None;
    let mut table = None;
    let mut discourse = None;
    let mut fence = None;
    let mut translation = false;
    let mut comment = false;
    let mut example = false;
    let mut out = vec![];
    let mut pos = 0;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let raw = Part {
            s: line,
            pos,
            line: i + 1,
        };
        pos += line.len();
        let original = line.trim();
        let quoted = original.starts_with('>');
        let s = original.trim_start_matches('>').trim_start();
        if let Some(delim) = fence {
            if s.starts_with(delim) {
                fence = None
            }
            continue;
        }
        if s.starts_with("```") || s.starts_with("~~~") {
            fence = Some(&s[..3]);
            continue;
        }
        if comment || s.starts_with("<!--") {
            comment = !s.contains("-->");
            continue;
        }
        if translation {
            if s == ":::" {
                translation = false
            }
            continue;
        }
        if s == ":::en" {
            translation = true;
            continue;
        }
        if s.is_empty() {
            table = None;
            continue;
        }
        if s.starts_with(":::") {
            example = s != ":::";
            continue;
        }
        // A normative restriction may be placed in a quoted note list.
        // A quotation can support candidate retrieval but not certify a rule.
        if quoted && (!list_item(s) || raw.sub(s).classify(MODES).is_none()) {
            continue;
        }
        if example || s.starts_with("<!") || s.starts_with("<!--") {
            continue;
        }
        let s = s.split("<!--").next().unwrap_or("").trim();
        if s.is_empty() {
            continue;
        }
        let title = s.trim_start_matches('#');
        if title.len() < s.len() && title.starts_with(' ') {
            let depth = s.len() - title.len();
            headings.retain(|(n, _)| *n < depth);
            headings.push((depth, raw.sub(title.split(":en{").next().unwrap().trim())));
            list = None;
            table = None;
            discourse = None;
            continue;
        }
        let part = raw.sub(s);
        let mut context: Vec<_> = headings.iter().map(|(_, x)| *x).collect();
        if s.starts_with('|') {
            if s.chars().all(|c| "-: |\t".contains(c)) {
                continue;
            }
            if let Some(header) = table {
                context.push(header)
            } else {
                table = Some(part);
                continue;
            }
        } else {
            table = None
        }
        if list_item(s) || table.is_some() {
            if let Some(intro) = list {
                context.push(intro);
            }
            discourse = None;
        } else if !s.ends_with(['：', ':']) {
            list = None;
        }
        if s.ends_with(['：', ':']) {
            list = Some(part);
        }
        if s.starts_with("例如")
            || s.starts_with("下例")
            || s.starts_with("示例")
            || s.starts_with("For example")
        {
            continue;
        }
        let mut start = 0;
        let mut in_code = false;
        let mut in_example = false;
        let mut last_clause: Option<Part<'_>> = None;
        for (j, ch) in s.char_indices().chain([(s.len(), '\0')]) {
            if ch == '`' {
                in_code = !in_code;
            }
            if in_code && ch != '\0' {
                continue;
            }
            if matches!(ch, '。' | '；' | '\0')
                || ch == '.'
                    && (j + 1 == s.len() || s[j + 1..].starts_with(' '))
                    && !(start == 0 && s[..j].bytes().all(|c| c.is_ascii_digit()))
            {
                let seg = part.cut(start, j);
                if ["例如", "比如", "示例", "下例", "举例", "For example"]
                    .iter()
                    .any(|x| seg.s.starts_with(x))
                {
                    in_example = true;
                }
                if !in_example && !seg.s.is_empty() {
                    let inherits = seg.has(&[
                        "其中",
                        "它",
                        "此时",
                        "这种",
                        "上述",
                        "该",
                        "这些",
                        "如此",
                        "则",
                        "它们",
                        "该类型",
                        "其",
                        "上文",
                        "这意味着",
                        "如无",
                    ]);
                    let before = out.len();
                    clause(
                        seg,
                        &context,
                        if inherits { discourse } else { None },
                        &mut out,
                    );
                    // Same-paragraph references are discovery context,
                    // not equivalence between the two sentence subjects.
                    if let Some(prev) = last_clause {
                        for d in &mut out[before..] {
                            if inherits
                                || (!d.conditions.is_empty()
                                    && d.roles.iter().any(|r| r.kind == "literal")
                                    && prev.has(&["字面量", "literal"]))
                            {
                                d.roles.push(role("context", prev, &d.subject, ""));
                            }
                        }
                    }
                    last_clause = Some(seg);
                    if quoted {
                        for d in &mut out[before..] {
                            d.unknown
                                .push("quoted restriction requires normative scope".into());
                            d.roles
                                .push(role("quoted", raw.sub(original), &d.subject, ""));
                        }
                    }
                    if let Some(subject) = seg.subject() {
                        discourse = Some(subject);
                    }
                }
                start = j + ch.len_utf8();
            }
        }
    }
    if text.contains("```antlr")
        || text.contains("~~~antlr")
        || text.contains("```g4")
        || text.contains("~~~g4")
    {
        grammar(text, &mut out);
        out.sort_by_key(|d| d.span.start);
    }
    out
}

// A grammar production is a syntactic obligation. Neither matching its name
// nor the parser accepting an example proves implementation of that grammar.
fn grammar(text: &str, out: &mut Vec<Duty>) {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    starts.push(text.len());
    let mut cursor = 0;
    for rule in crate::production::grammar_rules::inspect(text).rules {
        let start = starts[rule.line - 1].max(cursor);
        let end = starts[rule.end_line];
        if start >= end {
            continue;
        }
        let Some(i) = text[start..end].find(&rule.name) else {
            continue;
        };
        let start = start + i;
        let mut quoted = None;
        let mut escaped = false;
        let mut stop = end;
        for (n, c) in text[start..end].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if quoted.is_some() {
                if c == '\\' {
                    escaped = true
                }
                if Some(c) == quoted {
                    quoted = None
                }
            } else if c == ';' {
                stop = start + n + 1;
                break;
            } else if c == '[' {
                quoted = Some(']')
            } else if c == '\'' || c == '"' {
                quoted = Some(c)
            }
        }
        cursor = stop;
        let p = Part {
            s: &text[start..stop],
            pos: start,
            line: rule.line,
        };
        let mut d = Duty {
            span: p.span(),
            subject: rule.name.clone(),
            action: "grammar".into(),
            stage: "parse".into(),
            op: "in".into(),
            outcome: "syntax".into(),
            modality: "assert".into(),
            roles: vec![role(
                "definition",
                p.cut(0, rule.name.len()),
                &rule.name,
                "syntax",
            )],
            terms: vec![rule.name],
            unknown: vec!["parser implementation requires grammar evidence".into()],
            ..Duty::default()
        };
        if !rule.supported {
            d.unknown.push("unsupported production".into())
        }
        for reference in rule.references {
            if reference.status != "local" {
                d.unknown
                    .push(format!("{}:{}", reference.status, reference.name));
            }
            if !d.terms.contains(&reference.name) {
                d.terms.push(reference.name);
            }
        }
        out.push(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Vec<Duty> {
        let duties = extract(&File::default(), s);
        for d in &duties {
            for range in d
                .roles
                .iter()
                .map(|r| &r.span)
                .chain(&d.conditions)
                .chain(&d.exceptions)
                .chain([&d.span])
            {
                assert_eq!(range.text, &s[range.start..range.end]);
                assert_eq!(
                    range.line,
                    1 + s[..range.start].bytes().filter(|&b| b == 10).count()
                );
            }
        }
        duties
    }
    #[test]
    fn separates_type_and_comparison_roles() {
        let rows = parse(
            "## 数据\r\n`Block` 的长度必须为 `Integer` 类型，且必须与实际长度相等，否则编译报错。\r\n",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].op, "is");
        assert_eq!(rows[1].op, "==");
        for k in ["declared", "actual", "violation"] {
            assert!(rows[1].roles.iter().any(|r| r.kind == k));
        }
        assert_eq!(rows[1].outcome, "diagnostic");
        assert_eq!(rows[1].subject, "Block");
        assert_eq!(parse("`Block` 的长度必须相等。")[0].outcome, "unknown");
    }
    #[test]
    fn inherited_scope_and_alternate_stage() {
        let rows = parse(
            "# `Table`\n以下规则：\n1. 如果索引大于或等于其长度，编译期可确定则报错，否则运行时抛出异常。\n:::en\nThe index must be valid.\n:::\n```text\n必须报错。\n```\n",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].subject, "Table");
        assert_eq!(rows[0].stage, "compile");
        assert_eq!(rows[1].stage, "runtime");
        assert_eq!(rows[1].outcome, "throw");
        assert_eq!(rows[0].conditions.len(), 2);
        for row in rows {
            assert_eq!(row.op, ">=");
            assert!(row.roles.iter().any(|r| r.kind == "limit"));
            assert!(
                !row.roles
                    .iter()
                    .any(|r| r.kind == "disjunction" || r.kind == "violation" || r.kind == "value")
            );
        }
    }
    #[test]
    fn independent_branch_locations_do_not_drop_shared_context() {
        let rows = parse("如果值过大，编译期间则报错，否则运行时抛出异常。");
        assert_eq!(rows.len(), 2);
        let first = arm_span(&rows[0], &rows).unwrap();
        let second = arm_span(&rows[1], &rows).unwrap();
        assert!(first.end <= second.start);
        assert!(first.text.contains("报错"));
        assert_eq!(second.text, "否则运行时抛出异常");
        assert_eq!(rows[0].conditions, rows[1].conditions);
        let rows = parse("`Packet` 允许作为参数类型，但不得作为返回类型。");
        assert!(arm_span(&rows[0], &rows).unwrap().text.contains("参数"));
        assert!(arm_span(&rows[1], &rows).unwrap().text.starts_with("但"));
        let rows = parse("`List` 的长度必须为正，且必须与大小相等，否则编译报错。");
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| arm_span(r, &rows).is_none()));
    }
    #[test]
    fn exclusions_do_not_assert_permission() {
        let rows =
            parse("## 排序\n- 两种方法不能重载，二者都为局部声明的除外。\n例如：`x` 可以重载。");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].modality, "forbid");
        assert_eq!(rows[0].exceptions[0].text, "二者都为局部声明的除外");
    }
    #[test]
    fn contrast_inherits_subject_but_not_modal() {
        let rows = parse("`Buffer` 允许作为参数类型，但不得作为返回类型。");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].modality, "may");
        assert_eq!(rows[1].modality, "forbid");
        assert_eq!(rows[1].subject, "Buffer");
        assert_eq!(rows[1].action, "return");
    }
    #[test]
    fn quotation_preserves_explicit_restrictions_only() {
        let rows = parse(
            "> 注意：\n> - 在某情形下，`Widget` 仅可作为 `Handler` 的返回类型。\n> :::en\n> - Widget must be a return type.\n> :::\n> - 其他是例子。",
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].modality, "must");
        assert_eq!(rows[0].subject, "Widget");
        assert_eq!(rows[0].action, "return");
        assert!(rows[0].roles.iter().any(|r| r.kind == "quoted"));
    }
    #[test]
    fn exception_brackets_and_identifiers() {
        let rows = parse(
            "# `Structure`\n除管理员外，禁止打开 `Resource`。\n局部变量 `example` 必须先声明。",
        );
        assert_eq!(rows[0].exceptions[0].text, "除管理员外");
        assert_eq!(rows[0].modality, "forbid");
        assert_eq!(rows[1].subject, "Structure");
    }
    #[test]
    fn a_guard_can_contain_nested_commas_and_alternatives() {
        let rows = parse("当 `Message<Key, Value>` 缺少键，或内容为空时，必须报告失败。");
        assert_eq!(
            rows[0].conditions[0].text,
            "当 `Message<Key, Value>` 缺少键，或内容为空时"
        );
        assert!(
            rows[0]
                .roles
                .iter()
                .any(|r| r.kind == "result" && r.span.text == "必须报告失败")
        );
    }
    #[test]
    fn grammar_is_not_an_example_or_an_execution_fact() {
        let rows = parse("```antlr4\nstart: item+ ;\nitem: ';' ;\n```");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].action, "grammar");
        assert_eq!(rows[0].terms, ["start", "item"]);
        assert_eq!(rows[1].span.text, "item: ';' ;");
    }
    #[test]
    fn table_range_uses_header_context() {
        let rows = parse("|类型|取值范围|\n|:--|---|\n|Index| -10 至 32 |");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].op, "in");
        assert!(
            rows[0]
                .roles
                .iter()
                .any(|r| r.kind == "scope" && r.span.line == 1)
        );
        assert_eq!(
            rows[0]
                .roles
                .iter()
                .filter(|r| r.kind == "value")
                .map(|r| r.span.text.as_str())
                .collect::<Vec<_>>(),
            ["-10", "32"]
        );
    }
}
