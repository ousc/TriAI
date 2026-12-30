//! Read-only replay of local comparisons over explicit domains. A valuation
//! at a comparison site does not establish entry-to-site reachability.
use super::*;
use serde_json::{Value, json};

fn limits((signed, width): (bool, u8)) -> Option<(i128, i128)> {
    match (signed, width) {
        (true, 128) => Some((i128::MIN, i128::MAX)),
        (false, 128) => None,
        (true, n) => Some((-(1i128 << (n - 1)), (1i128 << (n - 1)) - 1)),
        (false, n) => Some((0, (1i128 << n) - 1)),
    }
}

// Project only the parsed conversion itself. The range of a container's
// cardinality cannot be inferred from the width of its owner's pointer.
fn conversion(b: &Role, j: usize, s: &Slice) -> Option<Value> {
    let cast = b.span.text.trim().strip_prefix("static_cast<")?;
    let (target, inner) = cast.split_once(">(")?;
    let inner = inner.strip_suffix(')')?.trim();
    let (lo, hi) = limits(type_key(target)?)?;
    let mut sources = evidence(s, j)
        .filter(|(k, r)| *k == "type" && identifier(inner) && r.owner == inner)
        .map(|(_, r)| type_key(&r.span.text).and_then(limits));
    let src = sources
        .next()
        .flatten()
        .filter(|bounds| sources.all(|v| v.as_ref() == Some(bounds)));
    let preserved = src.map(|(l, h)| lo <= l && h <= hi);
    Some(json!({"operand":j,"expression":inner,"target":target,
        "preserving_interval":[lo.to_string(),hi.to_string()],
        "all_source_values_fit":preserved,
        "source_interval":src.map(|(l,h)|[l.to_string(),h.to_string()])}))
}

fn bit(a: i128, b: i128) -> u8 {
    match a.cmp(&b) {
        std::cmp::Ordering::Less => 1,
        std::cmp::Ordering::Equal => 2,
        std::cmp::Ordering::Greater => 4,
    }
}

// For comparisons with constants, produce maximal intervals by splitting at
// the thresholds and their successor. On each interval both tests are
// constant. No inference from a finite sample of interior values is needed.
fn cells(lo: i128, hi: i128, thresholds: &[i128]) -> Vec<(i128, i128)> {
    let mut cuts = vec![lo];
    for &v in thresholds {
        if v >= lo && v <= hi {
            cuts.push(v);
            if v < hi {
                cuts.push(v + 1);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.iter()
        .enumerate()
        .map(|(i, &a)| (a, cuts.get(i + 1).map_or(hi, |b| b - 1)))
        .collect()
}

#[derive(Default)]
struct Regions {
    count: usize,
    clause_only: Option<Value>,
    edge_only: Option<Value>,
    joint: Option<Value>,
}
impl Regions {
    fn add(&mut self, c: bool, p: bool, region: impl FnOnce() -> Value) {
        self.count += 1;
        let slot = match (c, p) {
            (true, false) => &mut self.clause_only,
            (false, true) => &mut self.edge_only,
            (true, true) => &mut self.joint,
            _ => return,
        };
        slot.get_or_insert_with(region);
    }
    fn finish(self, domain: Value) -> Value {
        let active = self.joint.is_some() || self.clause_only.is_some();
        let fires = self.joint.is_some() || self.edge_only.is_some();
        json!({"domain":domain,"cells":self.count,"joint":self.joint,
        "clause_only":self.clause_only,"edge_only":self.edge_only,
        "clause_implies_edge":active.then_some(self.clause_only.is_none()),
        "edge_implies_clause":fires.then_some(self.edge_only.is_none())})
    }
}

fn compare(d: &Duty, p: &Point, s: &Slice, pair: &Pair) -> Option<Value> {
    let slots = slots(d);
    if slots.len() != 2 || !binary_operands(p) || pair.mapping.len() != 2 {
        return None;
    }
    let mut clause = order_mask(&d.op)?;
    let mut actual = order_mask(&p.op)?;
    if d.roles.iter().any(|r| r.kind == "violation") {
        clause ^= 7
    }
    if !p.truth {
        actual ^= 7
    }
    let reverse = pair.mapping.contains(&(slots[0], 1));
    if reverse {
        actual = swapped(actual)
    }
    let mut regions = Regions::default();
    for j in 0..2 {
        let other = 1 - j;
        let Some(v) = numeric(&p.operands[other].span.text) else {
            continue;
        };
        let ty = int_type(s, p, j)?;
        let (lo, hi) = limits(ty)?;
        // A literal outside the represented type can change arithmetic
        // promotions. Retain the open gap instead of interpreting it.
        if !(lo..=hi).contains(&v) {
            return None;
        }
        let left = (j == 0) != reverse;
        let spec = numeric(&d.roles[slots[usize::from(left)]].span.text)?;
        if spec != v {
            return None;
        }
        for (a, b) in cells(lo, hi, &[v]) {
            let ord = if left { bit(a, v) } else { bit(v, a) };
            regions.add(clause & ord != 0, actual & ord != 0, || {
                json!([a.to_string(), b.to_string()])
            });
        }
        return Some(regions.finish(json!({"kind":"typed_interval","operand":j,"signed":ty.0,"bits":ty.1,"threshold":v.to_string()})));
    }
    // This is a conditional result on nonnegative mathematical counts.
    // Require *both* projections to be sourced. Overflow, signedness of
    // untyped projections and possible receiver aliasing remain open.
    if slots.iter().all(|&i| d.roles[i].unit == "count")
        && p.operands
            .iter()
            .all(|b| b.unit == "count" && !b.owner.is_empty())
        && p.operands[0].owner != p.operands[1].owner
        && pair
            .mapping
            .iter()
            .all(|&(i, j)| d.roles[i].kind == p.operands[j].kind && source_bound(s, j))
        && bound_domain(s, p).is_none()
    {
        let mut hi = None;
        for (j, b) in p.operands.iter().enumerate() {
            if b.span.text.contains("cast<") || b.span.text.contains(" as ") {
                let c = conversion(b, j, s)?;
                let limit = c["preserving_interval"][1].as_str()?.parse::<i128>().ok()?;
                hi = Some(hi.map_or(limit, |v: i128| v.min(limit)));
            }
        }
        for (ord, witness) in [(1, [0, 1]), (2, [0, 0]), (4, [1, 0])] {
            regions.add(clause & ord != 0, actual & ord != 0, || json!(witness));
        }
        return Some(regions.finish(json!({"kind":"abstract_count_order","min":0,
            "common_preserving_max":hi.map(|x|x.to_string()),"preconditions":["distinct projections","defined integer values","value-preserving conversion","mathematical comparison"],"source_domain_proven":false})));
    }
    let mask = bound_domain(s, p)?;
    let mask = if reverse { swapped(mask) } else { mask };
    for (cell, name) in [(1, "lt"), (2, "eq"), (4, "gt")] {
        if cell & mask != 0 {
            regions.add(clause & cell != 0, actual & cell != 0, || json!(name))
        }
    }
    Some(regions.finish(json!({"kind":"integer_order","mask":mask,"swapped":reverse})))
}

fn finite(d: &Duty, p: &Point, s: &Slice) -> Option<Value> {
    // Reuse the same bounded evaluator rather than inspecting cached verdicts.
    let mut temp = Pair::default();
    if d.op == "in" {
        enum_check(d, p, &mut temp)?
    } else {
        flag_check(d, p, s, &mut temp)?
    }
    let count = temp
        .reasons
        .iter()
        .find_map(|r| r.strip_prefix("finite_inputs:"))?
        .parse::<usize>()
        .ok()?;
    let witness = |kind: &str| temp.counter.iter().find_map(|r| r.strip_prefix(kind));
    let clause_only = witness("conditional:clause_only:");
    let edge_only = witness("conditional:branch_only:");
    let joint = !temp.gaps.iter().any(|g| g == "no_joint_trigger");
    Some(
        json!({"domain":if d.op=="in"{"qualified_tags_plus_other"}else{"boolean_valuations"},
        "cells":count,"joint_exists":joint,"clause_only":clause_only,"edge_only":edge_only,
        "clause_implies_edge":(joint||clause_only.is_some()).then_some(clause_only.is_none()),
        "edge_implies_clause":(joint||edge_only.is_some()).then_some(edge_only.is_none()),
        "open":temp.gaps}),
    )
}

/// Identity is the enclosing duty/point record. Roles, controls, calls and
/// spans are referenced by ordinal in that record and its immutable slice.
pub fn audit(d: &Duty, p: &Point, s: &Slice, pair: &Pair) -> Value {
    let unique = pair
        .mapping
        .iter()
        .enumerate()
        .all(|(k, (i, j))| pair.mapping[..k].iter().all(|(a, b)| a != i && b != j));
    let mapped = unique
        && pair
            .mapping
            .iter()
            .all(|&(i, j)| i < d.roles.len() && j < p.operands.len());
    if pair.mapping.is_empty()
        || !mapped
        || pair
            .gaps
            .iter()
            .any(|g| matches!(g.as_str(), "ambiguous_operand_mapping" | "mapping_budget"))
    {
        return json!({"scope":"unbound","proof":false});
    }
    if pair.status == "local_support"
        && guarded_slot(d, p, s).is_some_and(|local| local.mapping == pair.mapping)
    {
        let support = s
            .sources
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                matches!(
                    r.kind.as_str(),
                    "slot:return"
                        | "slot:parameter"
                        | "predicate:type"
                        | "effect:diagnostic-build"
                        | "control:true"
                        | "control:false"
                )
                .then_some(i)
            })
            .collect::<Vec<_>>();
        return json!({"version":VERSION,"scope":"source_guard_to_diagnostic_constructor","source_indices":support,
          "mapping":pair.mapping,"on_true":p.truth,"outside_scope":["diagnostic_delivery","all_entries","runtime_behavior","build_applicability"],
          "open_slice":s.unknown,"open_point":p.unknown,"establishes_implementation":false});
    }
    let casts = p
        .operands
        .iter()
        .enumerate()
        .filter_map(|(j, b)| conversion(b, j, s))
        .collect::<Vec<_>>();
    let domain = interval(d, p, s, pair)
        .or_else(|| finite(d, p, s))
        .or_else(|| {
            if d.conditions.is_empty() && d.exceptions.is_empty() {
                compare(d, p, s, pair)
            } else {
                None
            }
        });
    let bindings=pair.mapping.iter().map(|&(i,j)|{
        let a=&d.roles[i];let b=&p.operands[j];
        let sources=evidence(s,j).filter(|(k,_)|matches!(*k,"definition"|"type"|"parameter"|"argument"|"return"|"assignment"))
           .map(|(_,r)|[r.span.start,r.span.end]).collect::<Vec<_>>();
        json!({"slot":i,"operand":j,"same_role":a.kind==b.kind,"same_text":a.span.text==b.span.text,
            "unit_compatible":(known(&a.unit)&&known(&b.unit)).then_some(a.unit==b.unit),"sources":sources})
    }).collect::<Vec<_>>();
    // Even a closed local comparison is not a closed program path. An
    // unobserved branch can still produce the same effect, or prevent it.
    json!({"version":VERSION,"scope":"conditional_local_predicate","bindings":bindings,
      "comparison":domain,"conversions":casts,"program_bounds":{"lower":false,"upper":true},
      "unresolved_controls":p.controls.len()+s.controls.len(),"establishes_implementation":false})
}

// Disjunctions of conjunctions on one typed scalar. Refuse arithmetic,
// assignments, calls, implicit conversions and correlations with other
// variables. A comparison partition contains every endpoint, not just probes.
type Formula = Vec<Vec<(u8, i128)>>;
fn parse(text: &str, var: &str, lo: i128, hi: i128) -> Option<Formula> {
    if text.len() > 1024 || !identifier(var) {
        return None;
    }
    text.split("||")
        .map(|and| {
            and.split("&&")
                .map(|atom| {
                    let (lhs, mask, rhs) = ["<=", ">=", "!=", "==", "<", ">"]
                        .into_iter()
                        .find_map(|op| {
                            let (l, r) = atom.split_once(op)?;
                            Some((l.trim(), order_mask(op)?, r.trim()))
                        })?;
                    let (op, v) = if lhs == var {
                        (mask, numeric(rhs)?)
                    } else if rhs == var {
                        (swapped(mask), numeric(lhs)?)
                    } else {
                        return None;
                    };
                    (lo..=hi).contains(&v).then_some((op, v))
                })
                .collect()
        })
        .collect()
}
fn holds(f: &Formula, x: i128) -> bool {
    f.iter()
        .any(|and| and.iter().all(|(op, y)| *op & bit(x, *y) != 0))
}
fn interval(d: &Duty, p: &Point, s: &Slice, pair: &Pair) -> Option<Value> {
    if d.conditions.len() != 1
        || d.exceptions.len() > 1
        || d.roles.iter().any(|r| r.kind == "violation")
    {
        return None;
    }
    let (i, j) = pair.mapping.iter().copied().find(|&(i, j)| {
        identifier(&p.operands[j].span.text) && d.roles[i].span.text == p.operands[j].span.text
    })?;
    let var = &d.roles[i].span.text;
    if !evidence(s, j).any(|(k, r)| k == "parameter" && r.span.text == *var) {
        return None;
    }
    let ty = int_type(s, p, j)?;
    let (lo, hi) = limits(ty)?;
    let required = parse(
        explicit_condition(&d.conditions[0].text, false)?,
        var,
        lo,
        hi,
    )?;
    let except = if d.exceptions.is_empty() {
        vec![]
    } else {
        parse(
            explicit_condition(&d.exceptions[0].text, true)?,
            var,
            lo,
            hi,
        )?
    };
    let observed = parse(&guard_region(p).text, var, lo, hi)?;
    let cuts = required
        .iter()
        .chain(&except)
        .chain(&observed)
        .flatten()
        .map(|&(_, x)| x)
        .collect::<Vec<_>>();
    let intervals = cells(lo, hi, &cuts);
    if intervals.len() > 4096 {
        return None;
    }
    let mut regions = Regions::default();
    for (a, b) in intervals {
        regions.add(
            holds(&required, a) && !holds(&except, a),
            holds(&observed, a) == p.truth,
            || json!([a.to_string(), b.to_string()]),
        );
    }
    Some(
        regions
            .finish(json!({"kind":"integer_condition","variable":var,"signed":ty.0,"bits":ty.1})),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extrema_and_reverse_mixed_open_closed_bounds() {
        let f = parse("-8 < n && n <= 6 || n == 127", "n", -128, 127).unwrap();
        let ranges = cells(-128, 127, &[-8, 6, 127]);
        assert_eq!(ranges[0], (-128, -9));
        for (a, b) in ranges {
            for x in a..=b {
                assert_eq!(holds(&f, a), (-7..=6).contains(&x) || x == 127);
            }
        }
        assert!(parse("v = 2", "v", 0, 255).is_none());
        assert!(parse("v < -1", "v", 0, 255).is_none());
        assert!(parse("v < f()", "v", 0, 255).is_none());
        assert_eq!(
            cells(i128::MIN, i128::MAX, &[i128::MIN, i128::MAX]).len(),
            3
        );
    }
}

// A narrowly scoped source-level claim: under the recorded controls, a
// positive test on the return projection reaches a diagnostic constructor.
// No claim about report delivery, validity of every call, or completeness.
fn inside(outer: &Span, inner: &Span) -> bool {
    outer.end.checked_sub(outer.start) == Some(outer.text.len())
        && outer.start <= inner.start
        && inner.start < inner.end
        && inner.end <= outer.end
        && outer
            .text
            .get(inner.start - outer.start..inner.end - outer.start)
            == Some(inner.text.as_str())
}
fn one<'a>(src: &'a [Role], kind: &str) -> Option<(usize, &'a Role)> {
    let mut hits = src.iter().enumerate().filter(|(_, r)| r.kind == kind);
    let result = hits.next()?;
    hits.next().is_none().then_some(result)
}

pub(super) fn guarded_slot(d: &Duty, p: &Point, s: &Slice) -> Option<Pair> {
    if d.action != "return"
        || d.modality != "forbid"
        || d.op != "bool"
        || d.outcome != "return"
        || !d.unknown.is_empty()
        || !d.conditions.is_empty()
        || !d.exceptions.is_empty()
        || !identifier(&d.subject)
        || p.outcome != "diagnostic-build"
        || !p.truth
        || p.op != "bool"
        || p.stage != "typecheck"
        || !matches!(d.stage.as_str(), "unknown" | "compile" | "typecheck")
        || p.decl.end > p.guard.start
        || p.guard.end > p.effect.start
        || !inside(&p.effect, &p.effect)
        || !p.effect.text.contains('(')
        || !p.effect.text.ends_with(')')
        || p.unknown
            .iter()
            .any(|u| !matches!(u.as_str(), "diagnostic-commit" | "preceding-branch-failed"))
    {
        return None;
    }
    // Preserve the role in the actual conclusion. A modality in an earlier
    // clause cannot license a different role in the same sentence.
    let (subject, sub) = one(&d.roles, "subject")?;
    let (slot, ret) = one(&d.roles, "return")?;
    let (_, conclusion) = one(&d.roles, "conclusion")?;
    let (_, mode) = one(&d.roles, "modality")?;
    let (_, action) = one(&d.roles, "action")?;
    if !inside(&d.span, &sub.span)
        || sub.span.text != d.subject
        || !inside(&d.span, &conclusion.span)
        || !inside(&conclusion.span, &mode.span)
        || !inside(&conclusion.span, &ret.span)
        || action.span != ret.span
        || ret.unit != "type"
        || [ret, sub, action, mode, conclusion]
            .iter()
            .any(|r| r.owner != d.subject)
        || d.roles.iter().any(|r| {
            matches!(
                r.kind.as_str(),
                "condition" | "exception" | "disjunction" | "quantifier" | "conjunction"
            ) || (r.kind == "negation" && !inside(&mode.span, &r.span))
        })
    {
        return None;
    }
    if !binary_operands(p) {
        return None;
    }
    let [tag, arg] = &p.operands[..2] else {
        return None;
    };
    if tag.kind != "template"
        || arg.kind != "type"
        || tag.unit != "type"
        || arg.unit != "type"
        || !inside(&p.guard, &tag.span)
        || !inside(&p.guard, &arg.span)
        || !identifier(&tag.owner)
        || !identifier(&arg.owner)
        || !(tag.span.text == d.subject
            || ["Ty", "Type"]
                .iter()
                .any(|suffix| tag.span.text.strip_suffix(suffix) == Some(d.subject.as_str())))
        || p.guard.text != format!("{}<{}>({})", tag.owner, tag.span.text, arg.span.text)
    {
        return None;
    }
    let expr = &arg.span.text;
    let witness = |kind: &str| -> Option<&Span> {
        let (_, r) = one(&s.sources, kind)?;
        (r.owner == *expr && inside(&r.span, &r.span)).then_some(&r.span)
    };
    if witness("predicate:type")? != &p.guard || witness("effect:diagnostic-build")? != &p.effect {
        return None;
    }
    if !evidence(s, 1)
        .any(|(k, r)| k == "parameter" && r.span.text == arg.owner && inside(&p.decl, &r.span))
    {
        return None;
    }
    let origin = witness("slot:return")?;
    if inside(&arg.span, origin) {
        // Two field roles of the same formal, not similarly named fields
        // on other objects. Recheck the diagnostic's object as well.
        let params = witness("slot:parameter")?;
        let prefix = format!("{}.", arg.owner);
        if !origin.text.starts_with(&prefix)
            || !params.text.starts_with(&prefix)
            || params.text == origin.text
            || !p.effect.text.contains(&origin.text)
            || params.start < p.decl.end
            || params.end >= p.guard.start
        {
            return None;
        }
    } else {
        // The alternate form needs an independently resolved incoming slot.
        if !s.calls.iter().any(|c| {
            c.confirmed
                && !c.id.is_empty()
                && !c.id.starts_with("navigation:")
                && inside(&p.decl, &c.definition)
                && s.sources.iter().any(|r| {
                    r.kind.starts_with("argument:")
                        && r.span == *origin
                        && r.owner.starts_with(&format!("{}@", c.id))
                        && s.sources.iter().any(|f| {
                            f.kind.starts_with("formal:")
                                && r.owner == f.owner
                                && inside(&p.decl, &f.span)
                                && f.span
                                    .text
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                                    .last()
                                    == Some(arg.owner.as_str())
                        })
                })
        }) {
            return None;
        }
    }
    if p.controls.is_empty() {
        return None;
    }
    for c in &p.controls {
        let mut marks = s.sources.iter().filter(|r| {
            r.owner == *expr
                && r.span == *c
                && matches!(r.kind.as_str(), "control:true" | "control:false")
        });
        let mark = marks.next()?;
        if marks.next().is_some() || !inside(c, c) || c.start < p.decl.end || c.end >= p.guard.start
        {
            return None;
        }
        if p.unknown.iter().any(|u| u == "preceding-branch-failed")
            && c.end == p.controls.iter().map(|r| r.end).max()?
            && mark.kind != "control:false"
        {
            return None;
        }
    }
    Some(Pair {
        mapping: vec![(subject, 0), (slot, 1)],
        status: "local_support".into(),
        attempts: 1,
        reasons: vec![
            "guarded_return_type_to_diagnostic_construction".into(),
            "conditional_on_recorded_controls".into(),
            "no_report_or_entry_coverage_claim".into(),
        ],
        ..Default::default()
    })
}

#[cfg(test)]
mod slot_tests {
    use super::*;
    fn find(src: &str, x: &str) -> Span {
        let i = src.find(x).unwrap();
        span(src, i, i + x.len())
    }
    fn role(kind: &str, owner: &str, span: Span) -> Role {
        Role {
            span,
            owner: owner.into(),
            kind: kind.into(),
            unit: "type".into(),
        }
    }
    #[test]
    fn return_projection_is_a_local_construction_not_delivery() {
        let doc = "Stream must not be the result";
        let d = Duty {
            span: find(doc, doc),
            action: "return".into(),
            subject: "Stream".into(),
            modality: "forbid".into(),
            outcome: "return".into(),
            op: "bool".into(),
            stage: "unknown".into(),
            roles: [
                ("subject", "Stream"),
                ("action", "result"),
                ("modality", "must not"),
                ("return", "result"),
                ("conclusion", "must not be the result"),
            ]
            .into_iter()
            .map(|(k, x)| role(k, "Stream", find(doc, x)))
            .collect(),
            ..Duty::default()
        };
        let src = "void validate(Record node){ if (enabled) { validateAll(node.parameters); if (has<StreamType>(node.result.type())) emit(node.result); }}";
        let expr = "node.result.type()";
        let p = Point {
            decl: find(src, "void validate(Record node)"),
            guard: find(src, "has<StreamType>(node.result.type())"),
            effect: find(src, "emit(node.result)"),
            controls: vec![find(src, "enabled")],
            truth: true,
            op: "bool".into(),
            stage: "typecheck".into(),
            outcome: "diagnostic-build".into(),
            operands: vec![
                role("template", "has", find(src, "StreamType")),
                role("type", "node", find(src, expr)),
            ],
            ..Point::default()
        };
        let mut s = Slice {
            sources: vec![
                role("predicate:type", expr, p.guard.clone()),
                role("effect:diagnostic-build", expr, p.effect.clone()),
                role("control:true", expr, p.controls[0].clone()),
                role("slot:return", expr, find(src, "node.result")),
                role("slot:parameter", expr, find(src, "node.parameters")),
                role("parameter:1", "node", find(src, "node")),
            ],
            ..Slice::default()
        };
        let check = verify(&d, &p, &s);
        assert_eq!(check.status, "local_support");
        assert_eq!(check.mapping, vec![(0, 0), (3, 1)]);
        assert_eq!(
            audit(&d, &p, &s, &check)["establishes_implementation"],
            false
        );
        for n in 0..s.sources.len() {
            let mut broken = s.clone();
            broken.sources.remove(n);
            assert_ne!(verify(&d, &p, &broken).status, "local_support");
        }
        let mut bad = p.clone();
        bad.truth = false;
        assert_ne!(verify(&d, &bad, &s).status, "local_support");
        let mut permission = d.clone();
        permission.modality = "may".into();
        assert_ne!(verify(&permission, &p, &s).status, "local_support");
        s.sources
            .push(role("control:false", expr, p.controls[0].clone()));
        assert_ne!(verify(&d, &p, &s).status, "local_support");
    }
}
