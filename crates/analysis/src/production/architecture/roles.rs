//! AR03 / AR01 / AR08. A target and a successful exit say nothing about
//! whether a write succeeded. Preserve the operation, exit and observation
//! separately. Input bytes are addressed by revision and half-open intervals.
//! Rescan changed files (including heading/fence context), rejoin memberships,
//! selectors, empty buckets, and coverage certificates each snapshot. Nothing
//! here executes a command or grants authority to a document.
use super::{Evidence, Fact, File, digest};
use crate::production::alignment::{self, points};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

const VERSION: &str = "architecture-role/2";
const MAX_BYTES: usize = 262144;
const BUDGET: usize = 24;

fn attr<'a>(f: &'a Fact, name: &str) -> &'a str {
    f.attrs.get(name).map(String::as_str).unwrap_or_default()
}
fn put(f: &mut Fact, pairs: &[(&str, &str)]) {
    for &(k, v) in pairs {
        f.attrs.insert(k.into(), v.into());
    }
}
fn record(e: Evidence, stage: &str, kind: &str, object: &str) -> Fact {
    Fact {
        stage: stage.into(),
        kind: kind.into(),
        repo: e.file.repo.clone(),
        subject: e.file.path.clone(),
        condition: e.file.config.clone(),
        object: object.into(),
        status: "candidate".into(),
        evidence: vec![e],
        attrs: Map::from([("adapter".into(), VERSION.into())]),
        ..Fact::default()
    }
}
fn limited(file: &File, source: &str, stage: &str, line: usize, start: usize, out: &mut Vec<Fact>) {
    let text = source[start..].chars().take(96).collect::<String>();
    if text.is_empty() {
        return;
    }
    let mut f = record(
        Evidence {
            file: file.clone(),
            start,
            end: start + text.len(),
            line,
            text,
        },
        stage,
        "role_limit",
        "未检查的后续输入",
    );
    f.status = "unknown".into();
    f.gap = "adapter budget; coverage open".into();
    put(
        &mut f,
        &[
            ("resume_byte", &start.to_string()),
            ("bytes", &source.len().to_string()),
        ],
    );
    out.push(f)
}
fn contains(text: &str, list: &[&str]) -> bool {
    list.iter().any(|s| text.contains(s))
}
fn abridge(s: &str) -> String {
    s.chars().take(180).collect()
}
fn key(f: &File) -> alignment::File {
    alignment::File {
        path: f.path.clone(),
        config: f.config.clone(),
        commit: f.commit.clone(),
        repo: f.repo.clone(),
    }
}
fn from_span(file: &File, s: &alignment::Span) -> Evidence {
    Evidence {
        file: file.clone(),
        start: s.start,
        end: s.end,
        line: s.line,
        text: s.text.clone(),
    }
}
fn example(s: &str) -> bool {
    contains(
        s,
        &[
            "example",
            "counterexample",
            "示例",
            "举例",
            "反例",
            "例如",
            "for instance",
            "引述",
        ],
    )
}
fn modality(s: &str) -> &'static str {
    if contains(s, &["must not", "shall not", "禁止", "不得", "不允许"]) {
        "forbid"
    } else if contains(s, &["must ", "shall ", "必须", "应当"]) {
        "must"
    } else if contains(s, &["may ", "可以", "允许"]) {
        "allow"
    } else if contains(s, &["should ", "建议"]) {
        "advise"
    } else {
        ""
    }
}
fn document(file: &File, src: &str, out: &mut Vec<Fact>) {
    let mut headings: Vec<(usize, String)> = vec![];
    let mut fence = None;
    let mut offset = 0;
    let mut seen = Set::new();
    let mut language = "source";
    let mut comment = false;
    let mut procedural = false;
    let mut usage = 0;
    for (idx, raw) in src.split_inclusive('\n').enumerate() {
        let pos = offset;
        offset += raw.len();
        let s = raw.trim();
        if s.is_empty() {
            continue;
        }
        let start = pos + raw.len() - raw.trim_start().len();
        let e = || Evidence {
            file: file.clone(),
            start,
            end: start + s.len(),
            line: idx + 1,
            text: s.into(),
        };
        if comment || s.starts_with("<!--") {
            comment = !s.contains("-->");
            continue;
        }
        if s.starts_with("~~~") || s.starts_with("```") {
            if let Some(delim) = fence {
                if s.starts_with(delim) {
                    fence = None
                }
            } else {
                fence = Some(&s[..3]);
                procedural = matches!(
                    s[3..].trim(),
                    "bash" | "sh" | "shell" | "console" | "powershell" | ""
                )
            }
            continue;
        }
        if s.starts_with(":::") {
            language = if s == ":::en" { "en" } else { "source" };
            continue;
        }
        if s.starts_with('>') || s.len() > 2048 {
            continue;
        }
        let lc = s.to_ascii_lowercase();
        let depth = s.bytes().take_while(|c| *c == b'#').count();
        let title = fence.is_none() && (1..=6).contains(&depth) && s[depth..].starts_with(' ');
        if title {
            headings.retain(|(n, _)| *n < depth);
            headings.push((depth, abridge(s[depth..].trim())));
        }
        if headings
            .iter()
            .any(|(_, h)| example(&h.to_ascii_lowercase()))
            || example(&lc)
        {
            continue;
        }
        let scope = headings
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        if fence.is_some() {
            if !procedural || language != "source" {
                continue;
            }
            let mut words = s.trim_start_matches("$ ").split_whitespace();
            let cmd = words.next().unwrap_or_default();
            if !matches!(
                cmd,
                "cmake"
                    | "ninja"
                    | "make"
                    | "cargo"
                    | "ctest"
                    | "gradle"
                    | "mvn"
                    | "python3"
                    | "python"
                    | "sh"
                    | "bash"
                    | "git"
                    | "npm"
            ) {
                continue;
            }
            let mut target = "";
            let mut action = "命令用法";
            let args = words.collect::<Vec<_>>();
            if args.is_empty() {
                continue;
            }
            if let Some(i) = args.iter().position(|a| *a == "--target") {
                target = args.get(i + 1).copied().unwrap_or_default();
            }
            if cmd == "git" && matches!(args[0], "clone" | "fetch" | "pull") {
                action = "获取源码"
            } else if cmd == "ctest" || args.contains(&"test") {
                action = "测试步骤"
            } else if args.contains(&"--install") {
                action = "安装步骤"
            } else if (cmd == "cmake" && args.contains(&"--build"))
                || matches!(args[0], "build" | "compile" | "all")
            {
                action = "构建步骤"
            } else if matches!(cmd, "python3" | "python" | "sh" | "bash") {
                action = "脚本用法"
            }
            if usage >= BUDGET {
                if usage == BUDGET {
                    limited(file, src, "AR03", idx + 1, start, out)
                }
                usage += 1;
                continue;
            }
            usage += 1;
            let mut f = record(e(), "AR03", "instruction", action);
            f.status = "declared".into();
            put(
                &mut f,
                &[
                    ("entry", cmd),
                    ("selector", target),
                    ("scope", &scope),
                    ("layer", "documentation"),
                    ("input", s),
                    ("modality", "advise"),
                ],
            );
            out.push(f);
            continue;
        }
        if language != "source" {
            continue;
        }
        let mut categories = Vec::new();
        if title && depth == 1 {
            categories.push("文档主题")
        }
        let start = lc.trim_start_matches(['*', '-', ' ']);
        if [
            "this repository ",
            "this project ",
            "this directory ",
            "this guide ",
            "this specification ",
            "本项目",
            "本仓库",
            "本指南",
            "本手册",
            "本规范",
            "本工具",
        ]
        .iter()
        .any(|k| start.starts_with(k))
            && contains(
                start,
                &[
                    "provides ",
                    "providing ",
                    "covers ",
                    "contains ",
                    "contain ",
                    "is ",
                    "includes ",
                    "aims ",
                    "describes ",
                    "提供",
                    "包含",
                    "介绍",
                    "指导",
                    "用于",
                    "旨在",
                    "支持",
                    "描述",
                    "定义",
                ],
            )
        {
            categories.push("文档自述");
        }
        if contains(
            &lc,
            &[
                "build guide",
                "building ",
                "how to build",
                "build instructions",
                "构建指南",
                "编译指南",
                "构建步骤",
                "安装指导",
            ],
        ) {
            categories.push("构建指导")
        }
        if contains(
            &lc,
            &["test suite", "test guide", "测试套", "测试指南", "测试用例"],
        ) {
            categories.push("测试说明")
        }
        if contains(
            &lc,
            &["release notes", "release guide", "发行说明", "发布说明"],
        ) {
            categories.push("发布说明")
        }
        if contains(
            &lc,
            &[
                "extension library",
                "standard library",
                "public api",
                "provides a ",
                "扩展库",
                "标准库",
                "公开接口",
                "提供了",
            ],
        ) {
            categories.push("接口说明")
        }
        for label in categories {
            if !seen.insert(label) {
                continue;
            }
            let mut f = record(e(), "AR01", "fragment", label);
            f.status = "declared".into();
            put(
                &mut f,
                &[
                    ("scope", &scope),
                    ("layer", "documentation"),
                    ("language", language),
                    ("modality", modality(&lc)),
                ],
            );
            out.push(f)
        }
    }
}
// Language-level shapes are a prefilter only. Neither a double pointer in
// a signature nor a public modifier proves external reachability.
fn entry_kind(s: &str) -> Option<&'static str> {
    let args = s.split_once('(')?.1;
    if args.contains("int ") && contains(args, &["char**", "char **", "char* ", "char *"]) {
        Some("command_shape")
    } else if contains(
        s,
        &[
            "public func ",
            "pub fn ",
            "export function ",
            "@Test",
            "#[test]",
        ],
    ) {
        Some("public_shape")
    } else if contains(
        args,
        &[
            "std::ostream",
            "std::istream",
            "std::ofstream",
            "std::ifstream",
        ],
    ) {
        Some("stream_parameter")
    } else {
        None
    }
}
fn operation(outcome: &str) -> &'static str {
    match outcome {
        "throw" => "抛出异常",
        "return" => "条件返回",
        "diagnostic" | "diagnostic-build" => "诊断请求",
        "generate" => "生成请求",
        "assertion" => "校验",
        "assign" | "write" | "type-write" => "写入表达式",
        _ => "条件分支",
    }
}
pub fn scan(file: &File, source: &str, out: &mut Vec<Fact>) {
    let ext = file
        .path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let doc = matches!(ext.as_str(), "md" | "markdown" | "mdx" | "rst");
    if !doc {
        let eligible = match ext.as_str() {
            "cc" | "c" | "cxx" | "cpp" | "hpp" | "h" => {
                source.contains("char")
                    && source
                        .lines()
                        .any(|s| entry_kind(s) == Some("command_shape"))
                    || contains(source, &["std::ofstream", "std::ifstream"])
            }
            "cj" => source.contains("public func ") && source.contains("throw "),
            "ts" | "ets" | "js" => source.contains("export function ") && source.contains("throw "),
            "rs" => source.contains("pub fn ") && source.contains("return Err("),
            _ => false,
        };
        if !eligible {
            return;
        }
    }
    if source.len() > MAX_BYTES {
        limited(file, source, if doc { "AR01" } else { "AR03" }, 1, 0, out);
        return;
    }
    if doc {
        document(file, source, out);
        return;
    }
    let mut seen = Set::new();
    let mut n = 0;
    for p in points::extract(&key(file), source) {
        let Some(entry) = entry_kind(&p.decl.text) else {
            continue;
        };
        if p.decl.text.is_empty()
            || source.get(p.decl.start..p.decl.end) != Some(p.decl.text.as_str())
        {
            continue;
        }
        if entry == "public_shape" && p.outcome == "return" {
            continue;
        }
        if !seen.insert((p.decl.start, p.guard.start, p.effect.start, p.truth)) {
            continue;
        }
        if n == 8 || p.decl.text.len() + p.effect.text.len() + p.guard.text.len() > 1400 {
            limited(file, source, "AR03", p.decl.line, p.decl.start, out);
            break;
        }
        n += 1;
        let mut f = record(
            from_span(file, &p.decl),
            "AR03",
            "entry_effect",
            operation(&p.outcome),
        );
        f.gap = "entry visibility, path feasibility and effect completion unverified".into();
        put(
            &mut f,
            &[
                ("entry", &p.decl.text),
                ("entry_kind", entry),
                ("input", &p.guard.text),
                ("output", &p.effect.text),
                ("effects", &p.outcome),
                ("truth", if p.truth { "true" } else { "false" }),
                ("predicate", &p.op),
                (
                    "controls",
                    &serde_json::to_string(
                        &p.controls
                            .iter()
                            .map(|c| (c.start, c.end))
                            .collect::<Vec<_>>(),
                    )
                    .unwrap(),
                ),
                ("open", &serde_json::to_string(&p.unknown).unwrap()),
            ],
        );
        for span in [&p.guard, &p.effect].into_iter().chain(&p.controls) {
            if span.start < span.end
                && source.get(span.start..span.end) == Some(span.text.as_str())
                && span.text.len() < 1024
            {
                f.evidence.push(from_span(file, span))
            }
        }
        out.push(f)
    }
}

fn projection(f: &Fact, stage: &str, kind: &str, label: &str) -> Fact {
    let mut r = record(f.evidence[0].clone(), stage, kind, label);
    r.status.clone_from(&f.status);
    r.repo.clone_from(&f.repo);
    r.subject.clone_from(&f.subject);
    r.condition.clone_from(&f.condition);
    r.gap.clone_from(&f.gap);
    r.evidence.clone_from(&f.evidence);
    put(&mut r, &[("support", &f.id())]);
    r
}
fn stable(f: &Fact) -> bool {
    matches!(f.status.as_str(), "verified" | "declared")
}
fn local(f: &Fact) -> bool {
    !f.evidence.is_empty() && f.evidence[0].file.repo == f.repo
}
fn component_action(f: &Fact) -> Option<(&'static str, &'static str)> {
    match attr(f, "kind") {
        "executable" => Some(("构建可执行目标", "executable")),
        "library" => Some(("构建库目标", "library")),
        "custom" => Some(("触发自定义构建", "build")),
        "package" => Some(("声明软件包", "package")),
        "module" => Some(("声明模块", "module")),
        _ => None,
    }
}
// Fold only *unconfirmed* observations for display. Member IDs resolve to
// the original rows (including all endpoints and their source ranges).
// This is a directory, not a proof whose premises are interchangeable.
type Groups<'a> = Map<
    (
        &'a File,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
        &'a str,
    ),
    (usize, Vec<String>),
>;
fn grouped<'a>(groups: &mut Groups<'a>, f: &'a Fact, at: usize) -> bool {
    let key = (
        &f.evidence[0].file,
        f.kind.as_str(),
        f.subject.as_str(),
        f.condition.as_str(),
        f.status.as_str(),
        attr(f, "resource_kind"),
        attr(f, "scope"),
        f.target_repo.as_str(),
        f.gap.as_str(),
    );
    let bucket = groups.entry(key).or_insert_with(|| (at, vec![]));
    if bucket.0 == at {
        false
    } else {
        bucket.1.push(f.id());
        true
    }
}
fn finish(groups: Groups<'_>, out: &mut [Fact]) {
    for (_, (at, mut ids)) in groups {
        if ids.is_empty() {
            continue;
        }
        let r = &mut out[at];
        ids.push(attr(r, "support").to_owned());
        ids.sort();
        ids.dedup();
        put(
            r,
            &[
                ("display_count", &ids.len().to_string()),
                ("display_members", &serde_json::to_string(&ids).unwrap()),
                (
                    "display_scope",
                    "representative only; each source retains its own endpoints and semantics",
                ),
            ],
        );
    }
}
pub fn capabilities(facts: &[Fact], out: &mut Vec<Fact>) {
    let mut owners: Map<File, Vec<&Fact>> = Map::new();
    let mut groups = Groups::new();
    for f in facts
        .iter()
        .filter(|f| local(f) && f.kind == "member" && stable(f))
    {
        let mut file = f.evidence[0].file.clone();
        file.path.clone_from(&f.object);
        owners.entry(file).or_default().push(f);
    }
    for f in facts.iter().filter(|f| local(f) && f.status != "excluded") {
        let (action, effect, level) = match f.kind.as_str() {
            "component" => match component_action(f) {
                Some((a, b)) => (a, b, "declaration"),
                None => continue,
            },
            "entry_effect" => (f.object.as_str(), attr(f, "effects"), "local_candidate"),
            "instruction" => (f.object.as_str(), "instruction", "documentation"),
            "product" => match (attr(f, "facet"), attr(f, "action")) {
                ("document", _) => ("描述产品组成", "instruction", "documentation"),
                // Membership is an AR06 inventory fact, not an entry-to-effect path.
                ("archive", _) => continue,
                (_, "pack") => ("打包规则", "pack", "static_recipe"),
                (_, "install") => ("安装规则", "install", "static_recipe"),
                _ => continue,
            },
            "offer" => match attr(f, "resource_kind") {
                "api" | "abi" => ("接口供给线索", "export", "port_candidate"),
                "protocol" => ("协议供给线索", "communicate", "port_candidate"),
                "config" | "parameter" => ("配置入口线索", "configure", "port_candidate"),
                _ => continue,
            },
            "generate" => ("生成规则", "generate", "declaration"),
            "test" => ("测试入口", "test", "declaration"),
            "export" => ("导出声明", "export", "declaration"),
            "operation"
                if f.status == "verified"
                    && attr(f, "entry_bound") == "true"
                    && attr(f, "frame_bound") == "true"
                    && attr(f, "effect_bound") == "true"
                    && !attr(f, "entry").is_empty()
                    && !attr(f, "effects").is_empty() =>
            {
                (
                    f.object.as_str(),
                    attr(f, "effects"),
                    match attr(f, "level") {
                        "observed_success" | "observed_failure"
                            if !attr(f, "run").is_empty() && !attr(f, "instance").is_empty() =>
                        {
                            attr(f, "level")
                        }
                        "conditional" if !f.condition.is_empty() => "conditional",
                        _ => "static_path",
                    },
                )
            }
            _ => continue,
        };
        if level == "port_candidate" && grouped(&mut groups, f, out.len()) {
            continue;
        }
        let mut c = projection(f, "AR03", "capability", action);
        let entry = if !attr(f, "entry").is_empty() {
            attr(f, "entry")
        } else {
            &f.subject
        };
        let output = if !attr(f, "output").is_empty() {
            attr(f, "output")
        } else if f.kind == "instruction" {
            ""
        } else {
            &f.object
        };
        let input = if f.kind == "component" {
            &f.evidence[0].text
        } else {
            attr(f, "input")
        };
        put(
            &mut c,
            &[
                ("action", action),
                ("entry", entry),
                ("input", &abridge(input)),
                ("output", output),
                ("effects", effect),
                ("level", level),
                ("layer", level),
                ("source_kind", &f.kind),
            ],
        );
        for k in [
            "entry_kind",
            "predicate",
            "truth",
            "controls",
            "open",
            "run",
            "instance",
            "selector",
            "scope",
            "role",
        ] {
            if !attr(f, k).is_empty() {
                put(&mut c, &[(k, attr(f, k))])
            }
        }
        if f.kind == "product" && !attr(f, "component").is_empty() {
            c.subject = attr(f, "component").into()
        }
        if c.status == "verified"
            && f.kind == "operation"
            && (action.trim().is_empty()
                || input.trim().is_empty()
                || output.trim().is_empty()
                || attr(f, "output").trim().is_empty())
        {
            c.status = "unknown".into();
            c.gap = "missing input, operation or output binding".into();
        }
        if level == "port_candidate" {
            c.status = "candidate".into();
            c.gap = "resource port alone does not prove an entry path".into();
        } else if matches!(level, "declaration" | "documentation" | "static_recipe")
            && c.status == "verified"
        {
            c.status = "declared".into();
        }
        let file = &f.evidence[0].file;
        // An exact member joins an operation to a target, never to other
        // operations on that target. Preserve shared and conditional owners.
        let emit = |mut r: Fact, out: &mut Vec<Fact>| {
            let scenario = digest(&(&r.subject, entry, &r.condition, file, f.evidence[0].start));
            let association = digest(&(
                &r.subject,
                action,
                output,
                effect,
                &r.condition,
                level,
                file,
            ));
            put(&mut r, &[("scenario", &scenario), ("group", &association)]);
            out.push(r)
        };
        if f.kind == "entry_effect"
            && let Some(members) = owners.get(file)
        {
            for m in members {
                let mut r = c.clone();
                r.subject.clone_from(&m.subject);
                put(
                    &mut r,
                    &[("member", &m.id()), ("member_condition", &m.condition)],
                );
                r.evidence.extend(m.evidence.iter().cloned());
                if !m.condition.is_empty() {
                    r.condition.clone_from(&m.condition)
                }
                emit(r, out)
            }
        } else {
            emit(c, out)
        }
    }
    finish(groups, out);
}

fn requirement(f: &Fact) -> bool {
    f.kind == "demand" && attr(f, "resource_kind") == "requirement"
}
fn modality_of(f: &Fact) -> &str {
    let m = modality(&f.evidence[0].text.to_ascii_lowercase());
    if m.is_empty() { attr(f, "modality") } else { m }
}
fn describe(f: &Fact) -> Option<(&str, &str, bool)> {
    match f.kind.as_str() {
        "fragment" => Some((&f.object, "documentation", f.object == "文档自述")),
        "instruction" => Some((&f.object, "documentation", true)),
        _ if requirement(f) && matches!(modality_of(f), "must" | "forbid" | "allow" | "advise") => {
            Some(("规范条款", "documentation", true))
        }
        "contract" if f.status == "verified" => Some(("资源对接", "structure", false)),
        "capability" => Some(match attr(f, "level") {
            "declaration" if stable(f) => (
                &f.object,
                "structure",
                matches!(
                    attr(f, "effects"),
                    "library" | "executable" | "test" | "package"
                ),
            ),
            "static_recipe" if stable(f) => (&f.object, "structure", false),
            "static_path" | "conditional" if f.status == "verified" => {
                (&f.object, "structure", true)
            }
            "observed_success" | "observed_failure" if f.status == "verified" => {
                (&f.object, "runtime", true)
            }
            "archive" => return None,
            "documentation" => return None,
            _ => (&f.object, "hypothesis", false),
        }),
        _ => None,
    }
}
fn resource(f: &Fact) -> &str {
    ["resource", "resource_key", "output"]
        .into_iter()
        .map(|k| attr(f, k))
        .find(|s| !s.trim().is_empty())
        .unwrap_or_default()
}
fn summary(f: &Fact, label: &str, layer: &str) -> String {
    let value = match layer {
        "documentation" => abridge(&f.evidence[0].text),
        "structure" if f.kind == "contract" => {
            return format!("声明对接「{}」，未确认实际链接或使用", resource(f));
        }
        "hypothesis" => abridge(attr(f, "entry")),
        _ => abridge(attr(f, "output")),
    };
    match layer {
        "documentation" => format!("包含{label}「{value}」"),
        "hypothesis" => format!("可能涉及{label}「{value}」，入口或执行路径待核实"),
        "runtime" => format!("单次观测到{label}「{value}」"),
        _ => format!("存在{label}「{value}」的结构依据"),
    }
}
pub fn roles(facts: &[Fact], out: &mut Vec<Fact>) {
    // Tier is presentation priority (explicit self-description, target or
    // normative material), never a majority vote or certification of origin.
    let mut buckets: Map<_, Vec<&Fact>> = Map::new();
    for f in facts.iter().filter(|f| local(f) && f.status != "excluded") {
        let Some((label, layer, primary)) = describe(f) else {
            continue;
        };
        let e = &f.evidence[0];
        let subject = if requirement(f) {
            f.object.as_str()
        } else {
            f.subject.as_str()
        };
        let tier = if primary { "primary" } else { "secondary" };
        buckets
            .entry((
                &f.repo,
                &e.file.commit,
                &e.file.config,
                label,
                layer,
                tier,
                subject,
                if f.kind == "contract" {
                    Some((
                        &f.target_repo,
                        &f.object,
                        resource(f),
                        attr(f, "scope"),
                        attr(f, "consumer_target"),
                        attr(f, "label"),
                    ))
                } else {
                    None
                },
                &f.condition,
                &f.status,
            ))
            .or_default()
            .push(f)
    }
    for ((_, _, _, label, layer, tier, subject, _, _, _), mut sources) in buckets {
        sources.sort_unstable();
        sources.dedup();
        let first = sources[0];
        let mut r = projection(first, "AR01", "role", label);
        r.subject = subject.into();
        if layer == "hypothesis" {
            r.status = "candidate".into()
        }
        if requirement(first) {
            r.status = "declared".into();
            r.gap = "hosted clause only; authority, applicability and implementation open".into()
        }
        let supports = sources.iter().map(|s| s.id()).collect::<Vec<_>>();
        put(
            &mut r,
            &[
                ("priority", tier),
                ("layer", layer),
                ("description", &summary(first, label, layer)),
                ("supports", &serde_json::to_string(&supports).unwrap()),
                ("scope", "existence; not universal"),
                ("recipient", &first.target_repo),
                ("resource", resource(first)),
            ],
        );
        if first.kind == "contract" {
            for k in [
                "resource_kind",
                "resource_key",
                "consumer_target",
                "label",
                "scope",
                "selection",
                "consumption",
                "runtime",
            ] {
                if !attr(first, k).is_empty() {
                    put(&mut r, &[(k, attr(first, k))]);
                }
            }
            if resource(first).is_empty() || attr(first, "scope").is_empty() {
                r.status = "unknown".into();
                r.gap = "missing contract resource or evidence scope".into();
            }
        }
        out.push(r);
    }
}

// Three independent inputs: an obligation, implementation observations, and
// optionally a closed-world certificate for exactly one finite context.
// Equality of text keys is retrieval only. The positive and negative branches
// require an upstream identity binding and an applicability proof.
fn context(f: &Fact) -> Option<String> {
    let fields = ["relation", "layer", "scope", "snapshot", "object_id"];
    if f.subject.is_empty()
        || f.condition.is_empty()
        || fields.iter().any(|k| attr(f, k).is_empty())
    {
        return None;
    }
    let e = f.evidence.first()?;
    if e.file.config.is_empty() || e.file.commit.is_empty() {
        return None;
    }
    Some(digest(&(
        &f.repo,
        &f.subject,
        &f.condition,
        &e.file.commit,
        &e.file.config,
        fields.map(|k| attr(f, k)),
    )))
}
fn decision(intent: &Fact, observed: &[&Fact]) -> Fact {
    let mut r = projection(intent, "AR08", "deviation", "证据不足");
    r.status = "unknown".into();
    r.gap = "applicability, selector binding or observation coverage is open".into();
    let id = context(intent);
    let mode = attr(intent, "modality");
    let mut open = false;
    let mut pos = false;
    let mut counter = false;
    let mut closed = false;
    let mut reads = vec![];
    for f in observed {
        if id.is_none() || context(f) != id {
            continue;
        }
        reads.push(f.id());
        if f.status != "verified"
            || !f.gap.is_empty()
            || f.evidence.is_empty()
            || f.evidence.iter().any(|e| intent.evidence.contains(e))
        {
            open = true;
            continue;
        }
        if f.kind == "coverage" {
            closed |= ["enumeration", "adapter", "range", "keys"]
                .iter()
                .all(|k| !attr(f, k).is_empty())
                && ["truncated", "unresolved", "loss"]
                    .iter()
                    .all(|k| attr(f, k) == "false")
                && attr(f, "complete") == "true";
        } else if f.kind == "observation" && attr(f, "binding") == "verified" {
            match attr(f, "polarity") {
                "positive" => pos = true,
                "negative" => counter = true,
                _ => open = true,
            }
        } else {
            open = true
        }
        r.evidence.extend(f.evidence.iter().cloned());
    }
    reads.sort();
    put(
        &mut r,
        &[
            ("category", attr(intent, "relation")),
            ("read", &digest(&(id.clone(), reads))),
            ("modality", mode),
        ],
    );
    if attr(intent, "applicability") == "empty" && intent.status == "verified" {
        r.object = "适用范围不同".into();
        r.status = "excluded".into();
        r.gap = "empty applicable domain".into();
    } else if id.is_some()
        && intent.status == "verified"
        && attr(intent, "applicability") == "nonempty"
        && attr(intent, "binding") == "verified"
        && attr(intent, "exceptions") == "resolved"
        && attr(intent, "quantifier") == "per-context"
        && intent.gap.is_empty()
    {
        let (label, status, gap) = match (mode, pos, closed && !open) {
            (_, true, _) if counter => ("支持与反证并存", "conflict", "opposing observations"),
            ("forbid", true, _) => (
                "存在反例",
                "conflict",
                "positive observation of forbidden action",
            ),
            ("must", true, _) => ("一致", "verified", ""),
            ("must", false, true) => ("已证明缺失", "verified", ""),
            ("forbid", false, true) => ("一致", "verified", ""),
            ("allow" | "advise", false, _) => ("预期行为未观察", "unknown", "optional or advisory"),
            ("allow" | "advise", true, _) => ("部分支持", "verified", ""),
            _ => ("证据不足", "unknown", "incomplete observation coverage"),
        };
        r.object = label.into();
        r.status = status.into();
        r.gap = gap.into()
    }
    r
}
fn open_comparison(f: &Fact, category: &str, label: &str, reason: &str) -> Fact {
    let mut r = projection(f, "AR08", "deviation", label);
    r.status = "unknown".into();
    r.gap = reason.into();
    put(
        &mut r,
        &[
            ("category", category),
            ("read", attr(f, "bucket")),
            ("intent", attr(f, "demand")),
            ("observation", attr(f, "offer")),
            ("scope", attr(f, "scope")),
        ],
    );
    r
}
// For a bound "must pass through" obligation, search for a concrete
// bypass after excluding the mediator. Vertices here are *contextual*
// endpoint identities supplied by a verifier, never component labels.
fn bypass(intent: &Fact, rows: &[&Fact]) -> Fact {
    let mut r = open_comparison(
        intent,
        "预期组件边界与实际调用",
        "证据不足",
        "no proven bypass; graph coverage open",
    );
    let (source, target, via) = (
        intent.subject.as_str(),
        attr(intent, "object_id"),
        attr(intent, "via"),
    );
    if intent.status != "verified"
        || !intent.gap.is_empty()
        || attr(intent, "modality") != "must"
        || attr(intent, "binding") != "verified"
        || attr(intent, "applicability") != "nonempty"
        || attr(intent, "exceptions") != "resolved"
        || attr(intent, "quantifier") != "per-context"
        || context(intent).is_none()
        || via.is_empty()
        || target == via
        || source == via
        || source == target
    {
        return r;
    }
    let mut adj: Map<&str, Vec<&Fact>> = Map::new();
    let mut reads = vec![];
    for &edge in rows {
        if edge.kind != "observation" || context(edge) != context(intent) {
            continue;
        }
        reads.push(edge.id());
        if edge.status != "verified"
            || !edge.gap.is_empty()
            || attr(edge, "binding") != "verified"
            || attr(edge, "polarity") != "positive"
            || attr(edge, "frame_bound") != "true"
            || edge.evidence.iter().any(|e| intent.evidence.contains(e))
        {
            continue;
        }
        let (a, b) = (attr(edge, "from_endpoint"), attr(edge, "to_endpoint"));
        if !a.is_empty() && !b.is_empty() && a != via && b != via {
            adj.entry(a).or_default().push(edge)
        }
    }
    reads.sort();
    put(&mut r, &[("read", &digest(&reads))]);
    let mut queue = std::collections::VecDeque::from([source]);
    let mut parents = Map::new();
    while let Some(node) = queue.pop_front() {
        if node == target {
            break;
        }
        let Some(edges) = adj.get_mut(node) else {
            continue;
        };
        edges.sort_unstable();
        for edge in edges.iter().copied() {
            let next = attr(edge, "to_endpoint");
            if next != source && !parents.contains_key(next) {
                parents.insert(next, (node, edge));
                queue.push_back(next);
            }
        }
    }
    let mut path = vec![];
    let mut node = target;
    while node != source {
        let Some(&(prev, edge)) = parents.get(node) else {
            return r;
        };
        path.push(edge);
        node = prev;
    }
    path.reverse();
    for edge in &path {
        r.evidence.extend(edge.evidence.iter().cloned())
    }
    put(
        &mut r,
        &[(
            "bypass",
            &serde_json::to_string(&path.iter().map(|f| f.id()).collect::<Vec<_>>()).unwrap(),
        )],
    );
    r.status = "conflict".into();
    r.object = "存在反例".into();
    r.gap = "bound direct path bypasses mandatory mediator in one context".into();
    r
}
pub fn deviations(facts: &[Fact], out: &mut Vec<Fact>) {
    let mut index: Map<String, Vec<&Fact>> = Map::new();
    let mut builds: Map<_, Vec<&Fact>> = Map::new();
    let mut intended = Set::new();
    let mut groups = Groups::new();
    for f in facts.iter().filter(|f| local(f)) {
        if f.kind == "intent"
            && let Some(key) = context(f)
        {
            intended.insert(key);
        }
        if matches!(f.kind.as_str(), "coverage" | "observation")
            && let Some(id) = context(f)
        {
            index.entry(id).or_default().push(f)
        }
        if f.kind == "component" && stable(f) {
            builds.entry(f.object.as_str()).or_default().push(f)
        }
    }
    for f in facts.iter().filter(|f| local(f)) {
        if f.kind == "intent" {
            let bucket = context(f)
                .and_then(|id| index.get(&id))
                .map(Vec::as_slice)
                .unwrap_or_default();
            out.push(if !attr(f, "via").is_empty() {
                bypass(f, bucket)
            } else {
                decision(f, bucket)
            });
            continue;
        }
        if f.kind == "observation"
            && f.status == "verified"
            && attr(f, "polarity") == "positive"
            && attr(f, "binding") == "verified"
            && let Some(key) = context(f)
            && !intended.contains(&key)
        {
            let mut r = open_comparison(
                f,
                attr(f, "relation"),
                "实现额外行为",
                "observation outside the indexed intentions; not a violation",
            );
            r.status = "candidate".into();
            put(
                &mut r,
                &[("observation", &f.id()), ("read", &digest(&(key, 0usize)))],
            );
            out.push(r);
            continue;
        }
        if f.kind == "instruction" {
            let target = attr(f, "selector");
            if target.is_empty() {
                continue;
            }
            let hits = builds.get(target).map(Vec::as_slice).unwrap_or_default();
            let mut r = open_comparison(
                f,
                "构建指导与构建程序",
                if hits.is_empty() {
                    "预期行为未观察"
                } else {
                    "证据不足"
                },
                "target spelling alone cannot establish the configured build root, variant or execution",
            );
            put(
                &mut r,
                &[
                    ("selector", target),
                    ("read", &digest(&hits)),
                    ("matches", &hits.len().to_string()),
                ],
            );
            if let [g] = hits {
                r.target_repo.clone_from(&g.repo);
                put(&mut r, &[("observation", &g.id())]);
                r.evidence.extend(g.evidence.iter().cloned())
            }
            out.push(r);
            continue;
        }
        if f.kind == "product" && attr(f, "facet") == "document" {
            out.push(open_comparison(
                f,
                "预期产物与实际交付",
                "预期行为未观察",
                "no matching delivery attestation in this observation channel",
            ));
            continue;
        }
        if !matches!(f.kind.as_str(), "contract" | "open_port") {
            continue;
        }
        let kind = attr(f, "resource_kind");
        let category = match kind {
            "requirement" => "规范与实现",
            "abi" | "api" | "protocol" => "声明接口与实际导出",
            "tool" | "config" | "parameter" => "构建指导与构建程序",
            "package" | "library" => "预期依赖与实际消费",
            "behavior" => "声明能力与实际效果",
            _ => continue,
        };
        // Open ports are holes in this projection. They never imply missing
        // implementation, or a violation on the unobserved side.
        if f.kind == "open_port" {
            if !attr(f, "demand").is_empty()
                && kind == "requirement"
                && !grouped(&mut groups, f, out.len())
            {
                out.push(open_comparison(f, category, "预期行为未观察", &f.gap));
            }
            continue;
        }
        if f.status == "candidate" && grouped(&mut groups, f, out.len()) {
            continue;
        }
        let label = match (f.status.as_str(), attr(f, "scope")) {
            ("excluded", "guard-intersection") => "适用范围不同",
            ("verified", "lexical-target-link-declaration") => "部分支持",
            _ => "证据不足",
        };
        let reason = if f.gap.is_empty() {
            "declaration only; consumption and execution unobserved"
        } else {
            &f.gap
        };
        let mut r = open_comparison(f, category, label, reason);
        if label == "部分支持" {
            r.status = "candidate".into()
        }
        if label == "适用范围不同" {
            r.status = "excluded".into()
        }
        r.target_repo.clone_from(&f.target_repo);
        out.push(r)
    }
    finish(groups, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(path: &str) -> File {
        File {
            repo: "7f1".into(),
            commit: "a".repeat(40),
            path: path.into(),
            config: "debug".into(),
        }
    }
    fn fact(kind: &str, path: &str, text: &str) -> Fact {
        let mut f = record(
            Evidence::at(&file(path), text, 0, text.len()),
            "AR02",
            kind,
            text,
        );
        f.status = "verified".into();
        f.subject = "node".into();
        f.condition = "host".into();
        put(
            &mut f,
            &[
                ("binding", "verified"),
                ("scope", "target"),
                ("layer", "static"),
                ("relation", "reads"),
                ("snapshot", "plan-1"),
                ("object_id", "object-a"),
            ],
        );
        f
    }
    fn intent() -> Fact {
        let mut f = fact("intent", "guide", "must read");
        put(
            &mut f,
            &[
                ("modality", "must"),
                ("applicability", "nonempty"),
                ("exceptions", "resolved"),
                ("quantifier", "per-context"),
            ],
        );
        f
    }
    fn coverage() -> Fact {
        let mut f = fact("coverage", "trace", "complete set");
        put(
            &mut f,
            &[
                ("complete", "true"),
                ("adapter", "1"),
                ("enumeration", "reads"),
                ("range", "test-A"),
                ("keys", "object-a"),
                ("truncated", "false"),
                ("loss", "false"),
                ("unresolved", "false"),
            ],
        );
        f
    }
    #[test]
    fn no_negative_from_absence_or_revoked_coverage() {
        let d = intent();
        let mut k = coverage();
        assert_eq!(decision(&d, &[]).status, "unknown");
        assert_eq!(decision(&d, &[&k]).object, "已证明缺失");
        let mut unresolved = fact("observation", "input", "pending");
        unresolved.status = "candidate".into();
        assert_eq!(decision(&d, &[&k, &unresolved]).status, "unknown");
        for attr in ["loss", "unresolved", "truncated"] {
            let mut bad = k.clone();
            put(&mut bad, &[(attr, "true")]);
            assert_eq!(decision(&d, &[&bad]).status, "unknown");
        }
        k.evidence[0].file.config = "release".into();
        assert_eq!(decision(&d, &[&k]).status, "unknown");
    }
    #[test]
    fn identity_is_not_spelling_and_counterevidence_survives() {
        let mut d = intent();
        let mut o = fact("observation", "source", "read");
        put(&mut o, &[("polarity", "positive")]);
        assert_eq!(decision(&d, &[&o]).object, "一致");
        let mut n = o.clone();
        put(&mut n, &[("polarity", "negative")]);
        assert_eq!(decision(&d, &[&o, &n]).status, "conflict");
        put(&mut d, &[("modality", "forbid")]);
        assert_eq!(decision(&d, &[&o]).object, "存在反例");
        o.evidence = d.evidence.clone();
        assert_eq!(decision(&d, &[&o]).status, "unknown");
        assert_eq!(decision(&d, &[&coverage()]).object, "一致");
        put(&mut d, &[("modality", "allow")]);
        assert_eq!(decision(&d, &[&coverage()]).status, "unknown");
    }
    #[test]
    fn quoted_commands_and_mirrors_cannot_grant_export_authority() {
        let mut invalid = vec![];
        scan(
            &file("custom.md"),
            "请简要说明本次修改是否提供给本仓库。\n",
            &mut invalid,
        );
        assert!(!invalid.iter().any(|f| f.object == "文档自述"));
        let mut fs = vec![];
        let s = "# Instructions\nThis project provides widgets.\n> cmake --build .\n```sh\ncmake --build . --target util\n```\n## Example\n```sh\ncmake --build . --target test\n```\n";
        scan(&file("moved.md"), s, &mut fs);
        assert_eq!(fs.iter().filter(|x| x.kind == "instruction").count(), 1);
        let mut out = vec![];
        capabilities(&fs, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(attr(&out[0], "level"), "documentation");
        let mut dev = vec![];
        deviations(&fs, &mut dev);
        assert_eq!(dev[0].status, "unknown");
        fs.push(fact("component", "source", "util"));
        deviations(&fs, &mut dev);
        assert_eq!(dev[1].status, "unknown");
        assert_eq!(dev[1].evidence.len(), 2);
        roles(&fs, &mut out);
        assert!(out.iter().any(|r| r.object == "文档自述"));
        assert!(!out.iter().any(|r| attr(r, "layer") == "runtime"));
    }
    #[test]
    fn preserve_conditional_exit_and_only_same_revision_memberships() {
        let src = "int dispatch(int n, char **v) { if (n == 1) { return 0; } return 1; }";
        let mut facts = vec![];
        scan(&file("moved.cpp"), src, &mut facts);
        assert!(
            facts.iter().any(|f| f.kind == "entry_effect"
                && f.evidence.iter().any(|e| e.text.contains("return 0")))
        );
        let m = fact("member", "root", "moved.cpp");
        let mut old = m.clone();
        old.subject = "other".into();
        old.evidence[0].file.commit = "b".repeat(40);
        facts.extend([m, old]);
        let mut out = vec![];
        capabilities(&facts, &mut out);
        assert!(!out.is_empty());
        for c in out {
            assert_eq!(c.subject, "node");
            assert_eq!(c.status, "candidate");
            assert_eq!(attr(&c, "level"), "local_candidate");
            assert!(!attr(&c, "member").is_empty());
        }
    }

    #[test]
    fn bypass_requires_a_bound_contiguous_path() {
        let mut d = intent();
        put(&mut d, &[("via", "middle")]);
        let mut a = fact("observation", "source", "first call");
        put(
            &mut a,
            &[
                ("polarity", "positive"),
                ("frame_bound", "true"),
                ("from_endpoint", "node"),
                ("to_endpoint", "next"),
            ],
        );
        let mut b = fact("observation", "source", "second call");
        put(
            &mut b,
            &[
                ("polarity", "positive"),
                ("frame_bound", "true"),
                ("from_endpoint", "next"),
                ("to_endpoint", "object-a"),
            ],
        );
        assert_eq!(bypass(&d, &[&a, &b]).object, "存在反例");
        put(&mut b, &[("from_endpoint", "different")]);
        assert_eq!(bypass(&d, &[&a, &b]).status, "unknown");
        put(
            &mut b,
            &[("from_endpoint", "next"), ("frame_bound", "false")],
        );
        assert_eq!(bypass(&d, &[&a, &b]).status, "unknown");
        let mut out = vec![];
        deviations(&[a], &mut out);
        assert_eq!(out[0].object, "实现额外行为");
        assert_eq!(out[0].status, "candidate");
    }

    #[test]
    fn unbound_ports_keep_individual_sources_and_config_partitions() {
        let mut a = fact("offer", "api", "first");
        put(&mut a, &[("resource_kind", "api")]);
        let mut b = a.clone();
        b.object = "second".into();
        let mut c = a.clone();
        c.condition = "alternate".into();
        let mut out = vec![];
        capabilities(&[a.clone(), b.clone(), c], &mut out);
        assert_eq!(out.len(), 2);
        let ids = attr(&out[0], "display_members");
        assert!(ids.contains(&a.id()) && ids.contains(&b.id()));
        assert!(out.iter().all(|x| x.status == "candidate"));
    }

    #[test]
    fn archive_inventory_never_implies_a_capability_or_repository_operation() {
        let mut item = fact("product", "bundle", "entry");
        put(&mut item, &[("facet", "archive"), ("action", "member")]);
        let mut out = vec![];
        capabilities(&[item.clone()], &mut out);
        assert!(out.is_empty());
        item.kind = "capability".into();
        put(&mut item, &[("level", "archive")]);
        roles(&[item], &mut out);
        assert!(out.is_empty());
    }
    #[test]
    fn static_resources_keep_individual_scope_conditions_and_support() {
        let mut a = fact("contract", "source.gn", "provider");
        put(
            &mut a,
            &[
                ("resource", "kit:first"),
                ("resource_kind", "gn-external"),
                ("scope", "declarations"),
                ("output", "wrong"),
            ],
        );
        let mut b = a.clone();
        put(&mut b, &[("resource", "kit:second")]);
        let mut c = a.clone();
        put(&mut c, &[("resource", ""), ("resource_key", "fallback")]);
        let mut out = vec![];
        roles(&[a.clone(), b, c], &mut out);
        assert_eq!(out.len(), 3);
        let r = out
            .iter()
            .find(|f| attr(f, "resource") == "kit:first")
            .unwrap();
        assert_eq!(r.status, "verified");
        assert_eq!(r.condition, a.condition);
        assert_eq!(attr(r, "scope"), "declarations");
        assert_eq!(attr(r, "support"), a.id());
        assert!(out.iter().any(|f| attr(f, "resource") == "fallback"));
    }
}
