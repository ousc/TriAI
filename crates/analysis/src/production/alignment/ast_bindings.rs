//! Bounded source-level bindings from an already sealed compiler AST.
//! A static declaration identifies the expression, not its runtime dispatch,
//! dynamic result, pointee identity, or the effect of an opaque implementation.
use super::*;

#[derive(Default)]
pub(super) struct Facts {
    // Each expression belongs to one concrete enclosing definition.
    templates: Vec<Pos>,
    casts: BTreeMap<Pos, String>,
    implicit_fields: BTreeMap<Pos, String>,
    assignments: BTreeMap<Pos, String>,
    tests: Vec<(Pos, Pos, Option<Pos>)>,
    control_hazard: bool,
    loop_regions: Vec<Pos>,
    // Local initializer range and the declaration identity it initializes.
    list_inits: BTreeMap<String, (Pos, Pos)>,
    locals: BTreeMap<String, (Pos, Pos)>,
    template_calls: BTreeMap<Pos, (String, String)>,
    range_slots: BTreeMap<String, (Pos, Pos, String)>,
    uses: BTreeMap<Pos, String>,
    fields: BTreeMap<Pos, String>,
    constants: BTreeSet<Pos>,
    branches: Vec<(Pos, Pos, bool)>,
    qualified: BTreeMap<Pos, String>,
    declarations: BTreeMap<Pos, String>,
    parameters: BTreeMap<String, Pos>,
}

fn var_root(v: &V) -> Option<&str> {
    match v["kind"].as_str()? {
        "DeclRefExpr"
            if matches!(
                v["referencedDecl"]["kind"].as_str()?,
                "ParmVarDecl" | "VarDecl"
            ) =>
        {
            v["referencedDecl"]["id"].as_str()
        }
        "MemberExpr" if v["referencedMemberDecl"].is_string() => var_root(kids(v).first()?),
        "ParenExpr" | "ImplicitCastExpr" if kids(v).len() == 1 => var_root(&kids(v)[0]),
        // An overloaded arrow is a projection on the receiver. This does not
        // prove which heap allocation the operator returns.
        "CXXOperatorCallExpr"
            if kids(v).len() == 2
                && kids(&kids(v)[0]).first()?["referencedDecl"]["name"] == "operator->" =>
        {
            var_root(&kids(v)[1])
        }
        _ => None,
    }
}

impl Facts {
    pub(super) fn collect(root: &V) -> Self {
        let mut result = Self::default();
        let mut pending = vec![root];
        while let Some(n) = pending.pop() {
            let kind = n["kind"].as_str().unwrap_or("");
            if matches!(
                kind,
                "LambdaExpr" | "CXXRecordDecl" | "BlockExpr" | "RecoveryExpr"
            ) {
                continue;
            }
            pending.extend(kids(n));
            let Some(range) = bounds(n) else { continue };
            match kind {
                "CXXStaticCastExpr" => {
                    if let Some(ty) = n["type"]["qualType"].as_str() {
                        result.casts.insert(range, ty.to_owned());
                    }
                }
                "BinaryOperator" if n["opcode"] == "=" => {
                    if let [lhs, rhs] = kids(n)
                        && lhs["kind"] == "DeclRefExpr"
                        && let Some(id) = var_root(lhs)
                        && let Some(pos) = bounds(rhs)
                    {
                        result.assignments.insert(pos, id.into());
                    }
                }
                "CXXOperatorCallExpr" => {
                    if let [callee, lhs, rhs] = kids(n)
                        && lhs["kind"] == "DeclRefExpr"
                        && kids(callee)
                            .first()
                            .is_some_and(|v| v["referencedDecl"]["name"] == "operator=")
                        && let Some(id) = var_root(lhs)
                        && let Some(pos) = bounds(rhs)
                    {
                        result.assignments.insert(pos, id.into());
                    }
                }
                "ForStmt" | "DoStmt" | "WhileStmt" | "SwitchStmt" | "CXXTryStmt" => {
                    result.loop_regions.push(range);
                }
                "GotoStmt" | "IndirectGotoStmt" | "LabelStmt" => result.control_hazard = true,
                "VarDecl" if n["init"].is_string() => {
                    // Clang starts direct-list construction at the declaration
                    // name, while the source expression starts at the brace.
                    if let (Some(id), Some(name), Some(rhs)) =
                        (n["id"].as_str(), token(&n["loc"]), kids(n).first())
                        && rhs["kind"] == "CXXConstructExpr"
                        && let Some(init) = bounds(rhs)
                        && init.0 == name.0
                        && init.1 > name.1
                    {
                        result
                            .list_inits
                            .insert(id.into(), (name, (name.1, init.1)));
                    }
                    if let (Some(id), Some(name), Some(rhs)) = (
                        n["id"].as_str(),
                        token(&n["loc"]),
                        kids(n).first().and_then(bounds),
                    ) && name.1 <= rhs.0
                        && rhs.1 <= range.1
                    {
                        result.locals.insert(id.into(), (name, rhs));
                    }
                }
                "ParmVarDecl" => {
                    if let (Some(id), Some(name)) = (n["id"].as_str(), token(&n["loc"])) {
                        result.parameters.insert(id.into(), name);
                    }
                }
                "CXXForRangeStmt" => {
                    result.loop_regions.push(range);
                    // Clang exposes the desugared range, its implicit iterators,
                    // and the explicit binding immediately preceding the body.
                    // Only map a direct parameter range; an adaptor can reorder
                    // or replace values and would need its own summary.
                    if let [_, range_decl, _, _, _, _, binding, body] = kids(n)
                        && let [source] = kids(range_decl)
                        && source["kind"] == "VarDecl"
                        && source["isImplicit"] == true
                        && let [input] = kids(source)
                        && input["kind"] == "DeclRefExpr"
                        && input["referencedDecl"]["kind"] == "ParmVarDecl"
                        && let Some(parent) = var_root(input)
                        && let [item] = kids(binding)
                        && item["kind"] == "VarDecl"
                        && item["isImplicit"] != true
                        && let (Some(id), Some(name), Some(span)) =
                            (item["id"].as_str(), token(&item["loc"]), bounds(body))
                    {
                        result
                            .range_slots
                            .insert(id.into(), (name, span, parent.to_string()));
                    }
                }
                "DeclRefExpr" => {
                    if let Some(id) = var_root(n) {
                        result.uses.insert(range, id.into());
                    }
                    if n["referencedDecl"]["kind"] == "EnumConstantDecl"
                        && n["referencedDecl"]["id"].is_string()
                    {
                        result.constants.insert(range);
                    }
                    if n["referencedDecl"]["kind"] == "ParmVarDecl"
                        && let Some(id) = var_root(n)
                    {
                        result.declarations.insert(range, id.into());
                    }
                }
                "IfStmt" => {
                    let children = kids(n);
                    let len = children.len();
                    let body_idx = len.saturating_sub(1 + usize::from(n["hasElse"] == true));
                    if body_idx > 0
                        && let (Some(begin), Some(end), Some(body)) = (
                            bounds(&children[0]),
                            bounds(&children[body_idx - 1]),
                            bounds(&children[body_idx]),
                        )
                    {
                        result.tests.push((
                            (begin.0, end.1.max(begin.1)),
                            body,
                            children.get(body_idx + 1).and_then(bounds),
                        ));
                    }
                    if n["hasVar"] == true || n["hasInit"] == true {
                        continue;
                    }
                    if let [guard, yes, rest @ ..] = kids(n)
                        && let Some(cond) = bounds(guard)
                    {
                        if let Some(body) = bounds(yes) {
                            result.branches.push((cond, body, true));
                        }
                        if n["hasElse"] == true
                            && let [no] = rest
                            && let Some(body) = bounds(no)
                        {
                            result.branches.push((cond, body, false));
                        }
                    }
                }
                "MemberExpr" => {
                    if let [base] = kids(n)
                        && base["kind"] == "CXXThisExpr"
                        && base["implicit"] == true
                        && n["referencedMemberDecl"].is_string()
                        && let Some(name) = n["name"].as_str()
                    {
                        result.implicit_fields.insert(range, name.to_owned());
                    }
                    if let Some(id) = var_root(n) {
                        result.fields.insert(range, id.into());
                    }
                }
                "CallExpr" | "CXXMemberCallExpr" => {
                    let Some(mut r) = kids(n).first() else {
                        continue;
                    };
                    while r["kind"] == "ImplicitCastExpr" && kids(r).len() == 1 {
                        r = &kids(r)[0]
                    }
                    let name = match r["kind"].as_str() {
                        Some("DeclRefExpr")
                            if matches!(
                                r["referencedDecl"]["kind"].as_str(),
                                Some("FunctionDecl" | "CXXMethodDecl")
                            ) && r["referencedDecl"]["id"].is_string() =>
                        {
                            r["referencedDecl"]["name"].as_str()
                        }
                        Some("MemberExpr") if r["referencedMemberDecl"].is_string() => {
                            r["name"].as_str()
                        }
                        _ => None,
                    };
                    if let (Some(name), Some(pos)) = (name, token(&r["range"]["end"])) {
                        if r["foundReferencedDecl"]["kind"] == "FunctionTemplateDecl"
                            && let Some(loc) = bounds(r)
                        {
                            result.templates.push(loc);
                            if let Some(ty) = n["type"]["qualType"].as_str() {
                                result.template_calls.insert(loc, (name.into(), ty.into()));
                            }
                        }
                        if r["kind"] == "DeclRefExpr"
                            && let Some(loc) = bounds(r)
                        {
                            result.qualified.insert(loc, name.into());
                        }
                        result.declarations.insert(pos, name.into());
                    }
                }
                _ => {}
            }
        }
        result
    }

    pub(super) fn bind(&self, text: &str, p: &Point, s: &mut Slice) {
        let window = p.decl.start..p.effect.end.max(p.guard.end);
        let valid =
            |r: Pos| window.start <= r.0 && r.1 <= window.end && text.get(r.0..r.1).is_some();
        let mut facts = vec![];
        for (cond, body, truth) in &self.branches {
            if body.0 <= p.guard.start
                && p.guard.end <= body.1
                && valid(*cond)
                && let Some(ctrl) = s.controls.iter().find(|c| (c.start, c.end) == *cond)
            {
                facts.push(Role {
                    kind: format!("continue-if-{truth}:{}", ctrl.start),
                    span: p.guard.clone(),
                    unit: "clang-branch".into(),
                    ..Default::default()
                });
            }
        }
        let mut supported = BTreeSet::new();
        for (a, b) in self
            .constants
            .iter()
            .copied()
            .chain(self.templates.iter().copied())
            .filter(|r| valid(*r))
        {
            // Only accept a constant or type token read from this slice.
            // Earlier unrelated switch labels may share a qualifier.
            if ![&p.guard, &p.effect]
                .into_iter()
                .chain(s.controls.iter())
                .chain(
                    s.sources
                        .iter()
                        .filter(|r| {
                            r.kind.starts_with("operand:") || r.kind.starts_with("definition:")
                        })
                        .map(|r| &r.span),
                )
                .any(|range| range.start <= a && b <= range.end)
            {
                continue;
            }
            let value = &text[a..b];
            let ty = self.templates.contains(&(a, b));
            let body = if ty {
                let Some((_, arg)) = value.split_once('<') else {
                    continue;
                };
                let Some(arg) = arg.strip_suffix('>') else {
                    continue;
                };
                // An arbitrary template argument may be a value expression.
                // Only classify an unambiguous type-level template parameter.
                arg
            } else {
                value
            };
            for name in s
                .unknown
                .iter()
                .filter_map(|v| v.strip_prefix("origin-open:"))
            {
                if body == name || (!ty && body.starts_with(&format!("{name}::"))) {
                    if ty && !ident(name) {
                        continue;
                    }
                    if !supported.insert(name.to_owned()) {
                        continue;
                    }
                    facts.push(Role {
                        kind: if ty {
                            "static-template".into()
                        } else {
                            "static-enum".into()
                        },
                        owner: name.to_owned(),
                        span: span(text, a, b),
                        unit: "clang-expression".into(),
                    });
                }
            }
        }
        // Name lookup is already resolved by Clang at each of these exact
        // expressions. Confirm a type argument only if the concrete result
        // type actually uses it (e.g. a cast returning T*).
        // Resolve direct uses in disjoint lexical blocks by DeclRef id.
        // Only discard an initializer when Clang identifies both declarations.
        // Neither the initial contents nor subsequent mutations are inferred.
        let mut excluded = BTreeSet::new();
        let mut required_ids = BTreeSet::new();
        let mut bound_ids = BTreeSet::new();
        let mut seen_lists = 0;
        let mut resolved_lists = 0;
        for r in &s.sources {
            let Some(slot) = r.kind.strip_prefix("definition:") else {
                continue;
            };
            if !r.span.text.starts_with('{') {
                continue;
            }
            seen_lists += 1;
            let Some(arg) = s
                .sources
                .iter()
                .find(|v| v.kind == format!("operand:{slot}") && v.span.text == r.owner)
            else {
                continue;
            };
            let Some(id) = self.uses.get(&(arg.span.start, arg.span.end)) else {
                continue;
            };
            let Some(&(name, init)) = self.list_inits.get(id) else {
                continue;
            };
            if !valid(name)
                || !valid(init)
                || init.1 > arg.span.start
                || text.get(name.0..name.1) != Some(&r.owner)
            {
                continue;
            }
            let actual =
                init.0 + text[init.0..init.1].len() - text[init.0..init.1].trim_start().len();
            required_ids.insert((slot, id));
            if actual != r.span.start || init.1 != r.span.end {
                // A nonempty initializer may already have contributed additional
                // transitive evidence. Do not remove just part of its slice.
                if !r.span.text.trim_matches(['{', '}']).trim().is_empty() {
                    continue;
                }
                let Some((_, &(shadow, _))) =
                    self.list_inits.iter().find(|&(other, &(decl, x))| {
                        other != id
                            && x.0 <= r.span.start
                            && x.1 == r.span.end
                            && text
                                .get(x.0..r.span.start)
                                .is_some_and(|v| v.trim().is_empty())
                            && text.get(decl.0..decl.1) == Some(&r.owner)
                    })
                else {
                    continue;
                };
                for ty in &s.sources {
                    if ty.kind == format!("type:{slot}")
                        && ty.owner == r.owner
                        && text
                            .get(ty.span.end..shadow.0)
                            .is_some_and(|t| t.trim().is_empty())
                    {
                        excluded.insert((ty.kind.clone(), ty.span.start));
                    }
                }
                excluded.insert((r.kind.clone(), r.span.start));
            } else {
                bound_ids.insert((slot, id));
                facts.push(Role {
                    kind: format!("list-origin:{slot}"),
                    owner: r.owner.clone(),
                    span: span(text, name.0, name.1),
                    unit: format!("use:{}", arg.span.start),
                });
            }
            resolved_lists += 1;
        }
        let scoped = seen_lists > 0 && resolved_lists == seen_lists && required_ids == bound_ids;
        if scoped {
            s.sources
                .retain(|r| !excluded.contains(&(r.kind.clone(), r.span.start)));
        }
        let defs = s
            .sources
            .iter()
            .filter(|r| r.kind.starts_with("definition:"))
            .collect::<Vec<_>>();
        let init = |r: &Role| {
            (scoped && r.span.text.starts_with('{'))
                || self.locals.values().any(|&((a, b), rhs)| {
                    valid((a, b))
                        && text.get(a..b) == Some(&r.owner)
                        && rhs == (r.span.start, r.span.end)
                })
        };
        let unambiguous_inits = !defs.is_empty()
            && defs.iter().all(|r| {
                init(r)
                    && !r.span.text.contains('?')
                    && !r.span.text.contains('#')
                    && defs.iter().all(|x| x.owner != r.owner || x.span == r.span)
            });
        let conditional_inits = !self.control_hazard
            && !defs.is_empty()
            && defs.iter().all(|r| {
                if r.span.text.contains('?') || r.span.text.contains('#') {
                    return false;
                }
                if init(r) {
                    return true;
                }
                let pos = (r.span.start, r.span.end);
                if self
                    .loop_regions
                    .iter()
                    .any(|&(a, b)| a <= pos.0 && pos.1 <= b)
                {
                    return false;
                }
                let Some(id) = self.assignments.get(&pos) else {
                    return false;
                };
                let Some(&((a, b), base)) = self.locals.get(id) else {
                    return false;
                };
                if text.get(a..b) != Some(&r.owner)
                    || !defs
                        .iter()
                        .any(|d| d.owner == r.owner && (d.span.start, d.span.end) == base)
                {
                    return false;
                }
                let mut matched = false;
                for &(test, yes, no) in &self.tests {
                    let inside = |body: Pos| body.0 <= pos.0 && pos.1 <= body.1;
                    let truth = inside(yes);
                    if !valid(test) || (!truth && !no.is_some_and(inside)) {
                        continue;
                    }
                    facts.push(Role {
                        kind: format!("write-if-{truth}:{}", pos.0),
                        span: span(text, test.0, test.1),
                        unit: format!("local:{a}"),
                        owner: r.owner.clone(),
                    });
                    matched = true;
                }
                matched
            });
        for (&(a, b), ty) in &self.casts {
            if valid((a, b))
                && s.sources
                    .iter()
                    .any(|r| r.kind.starts_with("operand:") && (r.span.start, r.span.end) == (a, b))
                && text[a..b].starts_with(&format!("static_cast<{ty}>"))
            {
                supported.insert(ty.clone());
                facts.push(Role {
                    kind: "cast-target".into(),
                    span: span(text, a, b),
                    owner: ty.clone(),
                    unit: "not-width-proof".into(),
                });
            }
        }
        for name in s
            .unknown
            .iter()
            .filter_map(|g| g.strip_prefix("origin-open:"))
        {
            for &r in &defs {
                let pos = (r.span.start, r.span.end);
                if let Some(id) = self.uses.get(&pos)
                    && let Some(&((a, b), rhs)) = self.locals.get(id)
                    && valid(rhs)
                    && text.get(a..b) == Some(name)
                    && name == r.span.text
                {
                    facts.push(Role {
                        kind: "local-input".into(),
                        span: span(text, rhs.0, rhs.1),
                        owner: name.into(),
                        unit: format!("local:{a}"),
                    });
                    supported.insert(name.to_owned());
                }
                for (&(a, b), field) in self
                    .implicit_fields
                    .range((r.span.start, 0)..(r.span.end, 0))
                {
                    if field == name && text.get(a..b) == Some(name) {
                        facts.push(Role {
                            kind: "implicit-receiver".into(),
                            span: span(text, a, b),
                            owner: name.into(),
                            unit: "this".into(),
                        });
                        supported.insert(name.to_owned());
                    }
                }
            }
        }
        let mut resolved_exits = 0;
        let mut candidate_exits = 0;
        for r in &s.sources {
            let Some(start) = r
                .kind
                .strip_prefix("prior-exit-candidate:")
                .and_then(|v| v.parse::<usize>().ok())
            else {
                continue;
            };
            candidate_exits += 1;
            if self.control_hazard {
                continue;
            }
            if let Some(&(test, body, _)) = self.tests.iter().find(|&&(test, body, _)| {
                test.0 == start
                    && valid(test)
                    && !self
                        .loop_regions
                        .iter()
                        .any(|&(a, b)| a <= test.0 && test.1 <= b)
                    && body.0 <= r.span.start
                    && r.span.end <= body.1
                    && body.1 <= p.guard.start
            }) {
                facts.push(Role {
                    kind: format!("exit-if-true:{start}"),
                    span: span(text, test.0, test.1),
                    unit: "conditional-exit".into(),
                    owner: String::new(),
                });
                for &(outer, _, other) in &self.tests {
                    let Some(other) = other else { continue };
                    if other.0 <= start && body.1 <= other.1 && valid(outer) {
                        facts.push(Role {
                            kind: format!("exit-if-false:{start}"),
                            span: span(text, outer.0, outer.1),
                            unit: "conditional-exit".into(),
                            owner: String::new(),
                        });
                    }
                }
                resolved_exits += 1;
            }
        }
        for (&(a, b), (name, ty)) in &self.template_calls {
            if !valid((a, b))
                || !s.sources.iter().any(|r| {
                    (r.kind.starts_with("operand:") || r.kind.starts_with("definition:"))
                        && r.span.start <= a
                        && b <= r.span.end
                })
            {
                continue;
            }
            let expr = &text[a..b];
            let Some((called, tail)) = expr.split_once('<') else {
                continue;
            };
            if called.rsplit("::").next() != Some(name.as_str()) {
                continue;
            }
            let arg = tail.trim_end_matches('>').trim_end_matches('*').trim();
            for symbol in [name.as_str(), arg] {
                if symbol != name
                    && (!ident(symbol)
                        || !ty
                            .split(|c: char| !c.is_alphanumeric() && c != '_')
                            .any(|v| v == arg))
                {
                    continue;
                }
                if s.unknown
                    .iter()
                    .any(|v| v.strip_prefix("origin-open:") == Some(symbol))
                    && supported.insert(symbol.to_string())
                {
                    facts.push(Role {
                        kind: "static-template-declaration".into(),
                        owner: symbol.to_string(),
                        unit: "clang-expression".into(),
                        span: span(text, a, b),
                    });
                }
            }
        }
        // A qualified static function reference binds the namespace and
        // class prefixes as qualifiers. They aren't unresolved variables.
        for (&(a, b), callee) in &self.qualified {
            if !valid((a, b))
                || !s.sources.iter().any(|r| {
                    (r.kind.starts_with("operand:") || r.kind.starts_with("definition:"))
                        && r.span.start <= a
                        && b <= r.span.end
                })
            {
                continue;
            }
            let path = text[a..b].split('<').next().unwrap_or_default();
            if path.rsplit("::").next() != Some(callee) {
                continue;
            }
            for name in s
                .unknown
                .iter()
                .filter_map(|g| g.strip_prefix("origin-open:"))
            {
                if (path.starts_with(&format!("{name}::")) || (path == name && path.contains("::")))
                    && supported.insert(name.to_owned())
                {
                    facts.push(Role {
                        kind: "static-qualifier".into(),
                        owner: name.to_owned(),
                        unit: "clang-expression".into(),
                        span: span(text, a, b),
                    });
                }
            }
        }
        for r in s.sources.iter().filter(|r| r.kind.starts_with("operand:")) {
            let pos = (r.span.start, r.span.end);
            if let Some(id)=self.uses.get(&pos)
                && let Some(&((a,b),body,ref input))=self.range_slots.get(id)
                && let Some(&(x,y))=self.parameters.get(input)
                && valid((a,b)) && valid((x,y))
                && body.0 <= pos.0 && pos.1 <= body.1
                && text.get(a..b)==Some(&r.span.text)
                // Later uses may be affected by writes or aliasing. Preserve
                // the first-use witness without extrapolating to other reads.
                && !self.uses.range((body.0,0)..pos).any(|(_,other)|other==id)
                && supported.insert(r.span.text.clone())
            {
                facts.push(Role {
                    kind: "range-element".into(),
                    span: span(text, a, b),
                    owner: r.span.text.clone(),
                    unit: format!("parameter:{x}"),
                });
                if let Some(slot) = r.kind.strip_prefix("operand:") {
                    facts.push(Role {
                        kind: format!("parameter:{slot}"),
                        span: span(text, x, y),
                        owner: text[x..y].into(),
                        unit: format!("binding:{a}"),
                    });
                }
                facts.push(Role {
                    kind: "range-source".into(),
                    span: span(text, x, y),
                    owner: text[x..y].into(),
                    unit: format!("binding:{a}"),
                });
            }
        }
        // Bind nested projection uses to their exact parameter declaration.
        // Only serialized byte positions, never process-local AST ids, escape.
        for d in &defs {
            let Some(slot) = d.kind.strip_prefix("definition:") else {
                continue;
            };
            if !self
                .template_calls
                .keys()
                .any(|&(a, b)| d.span.start <= a && b <= d.span.end)
            {
                continue;
            }
            for (&(a, b), id) in self.uses.range((d.span.start, 0)..(d.span.end, 0)) {
                if let Some(&(x, y)) = self.parameters.get(id)
                    && valid((a, b))
                    && b <= d.span.end
                    && s.sources.iter().any(|r| {
                        r.kind == format!("parameter:{slot}")
                            && (r.span.start, r.span.end) == (x, y)
                    })
                {
                    facts.push(Role {
                        kind: format!("param-use:{slot}"),
                        span: span(text, a, b),
                        owner: d.owner.clone(),
                        unit: format!("parameter:{x}"),
                    });
                }
            }
        }
        let mut calls = 0;
        let mut fields = 0;
        let mut bound_calls = 0;
        let mut bound_fields = 0;
        for r in &s.sources {
            let pos = (r.span.start, r.span.end);
            if r.kind.starts_with("open-call:") {
                calls += 1;
                if r.owner.is_empty() && self.declarations.get(&pos) == Some(&r.span.text) {
                    bound_calls += 1;
                    facts.push(Role {
                        kind: "static-callee".into(),
                        span: r.span.clone(),
                        unit: "clang-declaration".into(),
                        ..Default::default()
                    });
                }
            }
            if r.kind.starts_with("field:") {
                fields += 1;
                if let Some(root) = self.fields.get(&pos)
                    && let Some(&(a, b)) = self.parameters.get(root).or_else(|| {
                        self.locals
                            .get(root)
                            .filter(|&(_, rhs)| {
                                defs.iter()
                                    .any(|r| r.span.start == rhs.0 && r.span.end == rhs.1)
                            })
                            .map(|v| &v.0)
                    })
                    && valid((a, b))
                    && p.decl.start <= a
                    && (b <= p.decl.end || (self.locals.contains_key(root) && b <= pos.0))
                    && r.owner.split(['.', '-']).next() == text.get(a..b)
                {
                    bound_fields += 1;
                    if !supported.insert(r.owner.clone()) {
                        continue;
                    }
                    facts.push(Role {
                        kind: "static-projection".into(),
                        owner: r.owner.clone(),
                        unit: if self.locals.contains_key(root) {
                            format!("local:{a}")
                        } else {
                            format!("parameter:{a}")
                        },
                        span: r.span.clone(),
                    });
                }
            }
        }
        facts.sort_by_key(|r| (r.span.start, r.kind.clone(), r.owner.clone()));
        facts.dedup();
        let required = facts.iter().filter(|r| !s.sources.contains(r)).count();
        if s.sources.len() + required > MAX_STATES {
            return;
        }
        for v in facts {
            if !s.sources.contains(&v) {
                s.sources.push(v)
            }
        }
        s.unknown.retain(|g| match g.as_str() {
            "initializer-scope-open" => !scoped,
            "conditional-early-exit" => candidate_exits == 0 || resolved_exits != candidate_exits,
            "conditional-or-compound-write" => !unambiguous_inits && !conditional_inits,
            "unbound-call" => calls == 0 || calls != bound_calls,
            "field-owner-unproven" => fields == 0 || fields != bound_fields,
            _ => !g
                .strip_prefix("origin-open:")
                .is_some_and(|name| supported.contains(name)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_use_must_resolve_to_a_present_declaration_even_under_shadowing() {
        let code = "void f(){ {Vec row{};} {Vec row{}; read(row);} }";
        let point = Point {
            decl: span(code, 0, 8),
            guard: span(code, code.find("read").unwrap(), code.len() - 4),
            ..Default::default()
        };
        let mut f = Facts::default();
        let mut slice = Slice {
            unknown: vec![
                "initializer-scope-open".into(),
                "conditional-or-compound-write".into(),
            ],
            ..Default::default()
        };
        for (i, (a, _)) in code.match_indices("row{}").enumerate() {
            f.list_inits
                .insert(i.to_string(), ((a, a + 3), (a + 3, a + 5)));
            slice.sources.push(Role {
                kind: "definition:0".into(),
                owner: "row".into(),
                span: span(code, a + 3, a + 5),
                ..Default::default()
            });
        }
        let pos = code.rfind("row").unwrap();
        slice.sources.push(Role {
            kind: "operand:0".into(),
            span: span(code, pos, pos + 3),
            ..Default::default()
        });
        let resolve = |f: &Facts, mut s: Slice| {
            f.bind(code, &point, &mut s);
            s
        };
        assert!(
            resolve(&f, slice.clone())
                .unknown
                .iter()
                .any(|x| x == "initializer-scope-open")
        );
        f.uses.insert((pos, pos + 3), "1".into());
        let mut incomplete = slice.clone();
        incomplete.sources.remove(1);
        assert!(
            resolve(&f, incomplete)
                .unknown
                .iter()
                .any(|x| x == "initializer-scope-open")
        );
        let result = resolve(&f, slice);
        assert!(result.unknown.is_empty(), "{:?}", result.unknown);
        assert_eq!(
            result
                .sources
                .iter()
                .filter(|x| x.kind == "definition:0")
                .map(|x| x.span.start)
                .collect::<Vec<_>>(),
            vec![code.rfind("{}").unwrap()]
        );
    }

    #[test]
    fn preserve_guard_on_write_and_reject_repeated_mutation() {
        let code = "void f(){ auto row = src; if(ok){ row = next; } read(row); }";
        let loc = |name: &str| {
            let a = code.find(name).unwrap();
            (a, a + name.len())
        };
        let src = loc("src");
        let next = loc("next");
        let branch = loc("{ row = next; }");
        let point = Point {
            decl: span(code, 0, 8),
            guard: span(code, loc("read").0, code.len() - 3),
            ..Point::default()
        };
        let mut facts = Facts::default();
        facts.locals.insert("v".into(), (loc("row"), src));
        facts.assignments.insert(next, "v".into());
        facts.tests.push((loc("ok"), branch, None));
        let local = |facts: &Facts| {
            let mut s = Slice {
                sources: [src, next]
                    .map(|(a, b)| Role {
                        kind: "definition:0".into(),
                        owner: "row".into(),
                        span: span(code, a, b),
                        ..Role::default()
                    })
                    .to_vec(),
                unknown: vec!["conditional-or-compound-write".into()],
                ..Slice::default()
            };
            facts.bind(code, &point, &mut s);
            s
        };
        let resolved = local(&facts);
        assert!(resolved.unknown.is_empty());
        assert!(
            resolved
                .sources
                .iter()
                .any(|v| v.kind.starts_with("write-if-true:") && v.span.text == "ok")
        );
        facts.loop_regions.push(branch);
        assert!(!local(&facts).unknown.is_empty());
        facts.loop_regions.clear();
        facts.assignments.insert(next, "shadow".into());
        assert!(!local(&facts).unknown.is_empty());
    }
}
