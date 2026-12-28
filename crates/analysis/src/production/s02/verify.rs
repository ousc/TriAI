//! Independent frontend replay of S02 lookup and argument positions. Only
//! a confirmed call may contribute an enter/leave pair to the flow solver.
use super::{Package, flow::{Invocation, Program}, resolve::{Index, Resolution}};
use crate::{contract, nodes::Span, workspace::capture::File};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::Nat;

/// A checked native projection and its host-authenticated local dictionary.
/// Keep scalar arities and ordinals separate from identity translation.
pub struct Projection<'a> {
    pub checked: &'a contract::Checked,
    pub identities: BTreeMap<Nat, Nat>,
}

pub struct Formal {
    pub id: Nat,
    pub label: Option<String>,
    pub default: bool,
}

pub struct Call {
    pub site: Nat,
    /// Original order. None means explicitly positional.
    pub labels: Vec<Option<String>>,
    /// None is an explicitly discarded or void result.
    pub result: Option<Nat>,
}

pub struct Lookup {
    pub closed: bool,
    pub searched: Vec<Nat>,
    pub visible: BTreeSet<Nat>,
    pub viable: BTreeSet<Nat>,
    pub selected: Option<Nat>,
    pub missing_imports: Vec<Span>,
    pub call: Option<Call>,
}

/// Collected separately from the constraints used to discover candidates.
pub struct Frontend<'a> {
    pub package: [u8; 32],
    pub projections: Vec<Projection<'a>>,
    pub lookups: BTreeMap<Nat, Lookup>,
    pub signatures: BTreeMap<Nat, Vec<Formal>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    MissingInput, MissingImport, Compiler, OpenScope, CandidateMismatch,
    Selection, Site, Arity, Label, Argument, Default, Return,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub file: File,
    pub span: Span,
    pub reference: Option<Nat>,
    pub reason: Reason,
}

#[derive(Debug)]
pub enum Error { Unauthorized, Source, Identity }

pub struct Checked<'a, 'p> {
    pub(super) index: &'a Index<'p>,
    pub(super) program: &'a Program,
    bindings: BTreeMap<Nat, Nat>,
    diagnostics: Vec<Diagnostic>,
}

impl Checked<'_, '_> {
    pub fn bindings(&self) -> &BTreeMap<Nat, Nat> { &self.bindings }
    pub fn diagnostics(&self) -> &[Diagnostic] { &self.diagnostics }
}

struct Row {
    file: File,
    span: Span,
    values: Vec<Nat>,
}

#[derive(Default)]
struct Rows(BTreeMap<(String, Nat), Vec<Row>>);

impl Rows {
    fn get(&self, table: &str, key: &Nat) -> &[Row] {
        self.0.get(&(table.to_owned(), key.clone())).map_or(&[], Vec::as_slice)
    }

    fn load(&mut self, package: &Package, projection: &Projection<'_>) -> Result<(), Error> {
        let origin = projection.checked.origin();
        let file = File {slot: origin.slot.clone(), path: origin.path.clone()};
        let archive = package.compiler.get(&file).ok_or(Error::Source)?.archive();
        let call = &archive.invocation;
        if origin.language != archive.language || origin.target != call.target
            || origin.workspace_fingerprint != call.workspace_fingerprint
            || origin.digest != call.source_digest || origin.producer != call.producer
            || origin.version != call.version
        {
            return Err(Error::Source);
        }
        let ids = &projection.identities;
        if ids.values().collect::<BTreeSet<_>>().len() != ids.len() { return Err(Error::Identity); }
        for ((table, args), span) in &projection.checked.report().facts {
            let scalar = match table.as_str() {
                "formalAt" | "childAt" | "callArity" | "formalArity" => true,
                "enclosing" | "calleeName" | "returnSlot" => false,
                _ => continue,
            };
            let (first, rest) = args.split_first().ok_or(Error::Identity)?;
            let key = ids.get(first).ok_or(Error::Identity)?.clone();
            let mut values = Vec::new();
            for (i, arg) in rest.iter().enumerate() {
                values.push(if i == 0 && scalar { arg.clone() }
                    else { ids.get(arg).ok_or(Error::Identity)?.clone() });
            }
            self.0.entry((table.clone(), key)).or_default().push(Row {
                file: file.clone(), span: span.clone(), values,
            });
        }
        Ok(())
    }
}

fn unique(rows: &[Row], file: &File, span: &Span, value: &Nat) -> bool {
    matches!(rows, [r] if &r.file == file && &r.span == span && r.values.as_slice() == std::slice::from_ref(value))
}

fn at<'a>(rows: &'a [Row], position: usize, value: &Nat) -> Option<&'a Row> {
    let i = Nat::from(position as u64);
    let mut found = rows.iter().filter(|r| r.values.first() == Some(&i));
    let row = found.next()?;
    (found.next().is_none() && row.values.get(1) == Some(value)).then_some(row)
}

fn candidate<'a>(proof: &'a Lookup, resolved: &Resolution) -> Result<&'a Nat, Reason> {
    if !proof.missing_imports.is_empty() { return Err(Reason::MissingImport); }
    if !proof.closed || !resolved.undecided.is_empty() { return Err(Reason::OpenScope); }
    if proof.visible != resolved.nearest || proof.searched != resolved.searched
        || !proof.viable.iter().eq(resolved.applicable.keys())
    {
        return Err(Reason::CandidateMismatch);
    }
    let selected = proof.selected.as_ref().ok_or(Reason::Selection)?;
    if proof.viable.len() != 1 || !proof.viable.contains(selected)
        || resolved.binding.as_ref() != Some(selected)
    {
        return Err(Reason::Selection);
    }
    Ok(selected)
}

struct Audit<'a, 'p> {
    index: &'a Index<'p>,
    program: &'a Program,
    frontend: &'a Frontend<'a>,
    rows: Rows,
    calls: BTreeMap<&'a Nat, Vec<(&'a Nat, &'a Invocation)>>,
    reused: BTreeSet<Nat>,
}

impl Audit<'_, '_> {
    fn check(&self, reference: &Nat, file: &File, span: &Span) -> Result<Nat, Reason> {
        let proof = self.frontend.lookups.get(reference).ok_or(Reason::MissingInput)?;
        let usage = self.index.constraints.uses.get(reference).ok_or(Reason::MissingInput)?;
        let resolved = self.index.lookup(reference).map_err(|_| Reason::CandidateMismatch)?;
        let arities = self.rows.get("callArity", reference);
        let Some(call) = &proof.call else {
            if !usage.reference_only || self.calls.contains_key(reference) || !arities.is_empty() {
                return Err(Reason::Site);
            }
            return candidate(proof, &resolved).cloned();
        };
        let arity = usage.call_arity.ok_or(Reason::Arity)?;
        let count = Nat::from(arity as u64);
        if !unique(arities, file, span, &count) { return Err(Reason::Arity); }
        let selected = candidate(proof, &resolved)?;
        let [(owner, invocation)] = self.calls.get(reference).ok_or(Reason::Site)?.as_slice()
            else { return Err(Reason::Site) };
        let syntax = self.index.site(owner, reference).ok_or(Reason::Site)?;
        let site = &call.site;
        if self.frontend.projections.iter().any(|projection| {
            let source = projection.checked.origin();
            source.slot == file.slot && source.path == file.path
                && projection.checked.report().diagnostics.iter().any(|d| {
                    d.span.start < syntax.full.end && syntax.full.start < d.span.end
                })
        }) {
            return Err(Reason::Compiler);
        }
        if !unique(self.rows.get("calleeName", site), file, span, reference)
            || !unique(self.rows.get("enclosing", site), file, &syntax.full, owner)
            || !syntax.arguments.iter().eq(invocation.written.iter().map(|(_, s)| s))
            || call.labels.len() != syntax.arguments.len()
        {
            return Err(Reason::Site);
        }
        let (decl_file, decl_span) = self.index.location(selected).ok_or(Reason::Site)?;
        let signature = self.frontend.signatures.get(selected).ok_or(Reason::MissingInput)?;
        let expansion = usage.expansions.get(selected).ok_or(Reason::Arity)?;
        let children = self.rows.get("childAt", site);
        let formals = self.rows.get("formalAt", selected);
        if signature.len() != arity || expansion.positions.len() != arity
            || children.len() != arity || formals.len() != arity
            || !unique(self.rows.get("formalArity", selected), decl_file, &decl_span, &count)
        {
            return Err(Reason::Arity);
        }
        if let Some(body) = self.program.get(selected)
            && !body.parameters.iter().eq(signature.iter().map(|f| &f.id))
        {
            return Err(Reason::Argument);
        }
        let mut written = BTreeSet::new();
        let mut labels = BTreeSet::new();
        let mut defaults = BTreeSet::new();
        let mut values = BTreeSet::new();
        for (i, (formal, pos)) in signature.iter().zip(&expansion.positions).enumerate() {
            let declaration = at(formals, i, &formal.id).ok_or(Reason::Argument)?;
            if &declaration.file != decl_file { return Err(Reason::Argument); }
            if let Some(j) = pos {
                let (value, source) = invocation.written.get(*j).ok_or(Reason::Argument)?;
                let child = at(children, i, value).ok_or(Reason::Argument)?;
                if !written.insert(*j) || !values.insert(value)
                    || &child.file != file || child.span.start < source.start
                    || child.span.end > source.end || child.span.is_empty()
                {
                    return Err(Reason::Argument);
                }
                if let Some(label) = &call.labels[*j]
                    && (label.trim().is_empty() || formal.label.as_ref() != Some(label)
                        || !labels.insert(label))
                {
                    return Err(Reason::Label);
                }
            } else {
                let value = invocation.defaults.get(&i).ok_or(Reason::Default)?;
                let child = at(children, i, value).ok_or(Reason::Default)?;
                if !formal.default || !values.insert(value) || &child.file != file || child.span.is_empty()
                    || child.span.start < syntax.full.start || child.span.end > syntax.full.end
                    || invocation.written.iter().any(|(v, span)| v == value || span == &child.span)
                {
                    return Err(Reason::Default);
                }
                defaults.insert(i);
            }
        }
        if written.len() != invocation.written.len() || !defaults.iter().eq(invocation.defaults.keys()) {
            return Err(Reason::Default);
        }
        let slots = self.rows.get("returnSlot", site);
        if call.result != invocation.result { return Err(Reason::Return); }
        match &call.result {
            None if slots.is_empty() => {}
            Some(slot) if !self.reused.contains(slot) && unique(slots, file, &syntax.full, slot) => {}
            _ => return Err(Reason::Return),
        }
        Ok(selected.clone())
    }
}

pub fn check<'a, 'p>(
    index: &'a Index<'p>, program: &'a Program, frontend: &Frontend<'_>,
    authorize: impl FnOnce(&Package, &Program, &Frontend<'_>) -> bool,
) -> Result<Checked<'a, 'p>, Error> {
    if frontend.package != index.package.fingerprint || !authorize(index.package, program, frontend) {
        return Err(Error::Unauthorized);
    }
    let mut audit = Audit {
        index, program, frontend, rows: Rows::default(),
        calls: BTreeMap::new(), reused: BTreeSet::new(),
    };
    let mut out = Checked {index, program, bindings: BTreeMap::new(), diagnostics: vec![]};
    for (file, accepted) in &index.package.compiler {
        let archive = accepted.archive();
        for gap in &archive.gaps {
            out.diagnostics.push(Diagnostic {file: file.clone(), span: gap.span.clone(),
                reference: None, reason: Reason::Compiler});
        }
        if !accepted.uncovered().is_empty() {
            let spans = index.package.syntax.get(file).map(|s| s.imports.as_slice()).unwrap_or_default();
            for span in spans.iter().cloned().chain(spans.is_empty().then_some(0..0)) {
                out.diagnostics.push(Diagnostic {file: file.clone(), span,
                    reference: None, reason: Reason::MissingImport});
            }
        }
    }
    for file in index.package.gaps.keys() {
        out.diagnostics.push(Diagnostic {file: file.clone(), span: 0..0,
            reference: None, reason: Reason::MissingInput});
    }
    for projection in &frontend.projections {
        audit.rows.load(index.package, projection)?;
        let origin = projection.checked.origin();
        for gap in &projection.checked.report().diagnostics {
            out.diagnostics.push(Diagnostic {
                file: File {slot: origin.slot.clone(), path: origin.path.clone()},
                span: gap.span.clone(), reference: None, reason: Reason::Compiler,
            });
        }
    }
    let mut slots = BTreeSet::new();
    for (owner, body) in program {
        for (reference, invocation) in &body.calls {
            audit.calls.entry(reference).or_default().push((owner, invocation));
            if let Some(slot) = &invocation.result && !slots.insert(slot) {
                audit.reused.insert(slot.clone());
            }
        }
    }
    for reference in index.references() {
        let (file, span) = index.location(reference).ok_or(Error::Source)?;
        if let Some(proof) = frontend.lookups.get(reference) {
            for missing in &proof.missing_imports {
                out.diagnostics.push(Diagnostic {file: file.clone(), span: missing.clone(),
                    reference: Some(reference.clone()), reason: Reason::MissingImport});
            }
        }
        match audit.check(reference, file, &span) {
            Ok(selected) => { out.bindings.insert(reference.clone(), selected); }
            Err(reason) => out.diagnostics.push(Diagnostic {
                file: file.clone(), span, reference: Some(reference.clone()), reason,
            }),
        }
    }
    Ok(out)
}
