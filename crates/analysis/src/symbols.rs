//! Syntactic names and containing scopes. Local keys are interned by the
//! caller, so name identities can be shared across files within a release.
//! This pass deliberately never emits completeScope or resolved bindings.
use crate::{
    contract::{Language, Report},
    nodes::{Extraction, Kind, Span},
    syntax::Parsed,
};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;
use triai_core::package::{Nat, identity_key};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Scope(String),
    Occurrence(String),
    Name(String),
    Namespace(&'static str),
}

fn is_scope(kind: &str) -> bool {
    matches!(
        kind,
        "source_file"
            | "program"
            | "class_body"
            | "enum_body"
            | "interface_body"
            | "struct_body"
            | "extend_body"
            | "block"
            | "statement_block"
            | "function_definition"
            | "function_declaration"
            | "main_definition"
            | "method_definition"
            | "lambda_expression"
            | "arrow_function"
            | "function_expression"
    )
}

fn is_type(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Class | Kind::Interface | Kind::Struct | Kind::Enum | Kind::TypeAlias
    )
}

fn type_usage(node: Node<'_>) -> bool {
    node.kind() == "type_identifier" || node.parent().is_some_and(|p| p.kind() == "user_type")
}

fn exported(lang: Language, node: Node<'_>) -> bool {
    match lang {
        Language::Cangjie => {
            let Some(modifiers) = node
                .child_by_field_name("modifier")
                .or_else(|| crate::nodes::children(node).find(|n| n.kind().contains("modifier")))
            else {
                return false;
            };
            let text = modifiers.kind();
            if !text.contains("modifier") {
                return false;
            }
            let mut cursor = modifiers.walk();
            loop {
                if cursor.node().kind() == "public" {
                    return true;
                }
                if cursor.goto_first_child() {
                    continue;
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return false;
                    }
                }
            }
        }
        Language::ArkTs => std::iter::successors(node.parent(), |n| n.parent())
            .take_while(|n| !is_scope(n.kind()))
            .any(|n| n.kind() == "export_statement"),
    }
}

fn local_name(node: Node<'_>) -> Option<Node<'_>> {
    let field = |s: &str| node.child_by_field_name(s);
    match node.kind() {
        "variable_declaration" | "variable_declarator" => field("name"),
        "unnamed_parameter" | "named_parameter" | "default_parameter" | "import_alias" => {
            crate::nodes::children(node)
                .next()
                .filter(|n| n.kind() == "identifier")
        }
        "required_parameter" | "optional_parameter" => field("name").or_else(|| field("pattern")),
        "import_specifier" => field("alias").or_else(|| field("name")),
        _ => None,
    }
    .filter(|n| {
        matches!(n.kind(), "identifier" | "var_binding_pattern")
            && !n.is_missing()
            && !n.has_error()
    })
}

struct Builder<'a, F> {
    source: &'a str,
    file: Nat,
    names: BTreeSet<(usize, usize)>,
    report: Report,
    intern: F,
}

impl<F: FnMut(Key) -> Nat> Builder<'_, F> {
    fn emit(&mut self, name: &str, args: Vec<Nat>, span: &Span) {
        self.report
            .facts
            .push(((name.to_owned(), args), span.clone()));
    }
    fn declare_scope(&mut self, node: Node<'_>, parent: Option<Nat>) -> Nat {
        let span = node.byte_range();
        let id = (self.intern)(Key::Scope(identity_key(&[
            self.file.to_string(),
            span.start.to_string(),
            span.end.to_string(),
            node.kind().to_owned(),
        ])));
        self.emit("scopeFile", vec![id.clone(), self.file.clone()], &span);
        if let Some(p) = parent {
            self.emit("scopeLink", vec![id.clone(), 0.into(), p], &span);
        }
        id
    }
    fn record(
        &mut self,
        scope: &Nat,
        span: Span,
        role: u64,
        ty: bool,
        public: bool,
    ) -> Option<Nat> {
        if span.is_empty() || !self.names.insert((span.start, span.end)) {
            return None;
        }
        let text = self.source.get(span.clone())?;
        let occurrence = (self.intern)(Key::Occurrence(identity_key(&[
            self.file.to_string(),
            span.start.to_string(),
            span.end.to_string(),
            if role == 0 { "decl" } else { "ref" }.to_string(),
            "0".to_owned(),
        ])));
        let spelling = (self.intern)(Key::Name(text.to_owned()));
        let space = (self.intern)(Key::Namespace(if ty { "type" } else { "value" }));
        self.emit(
            "rangeAt",
            vec![
                occurrence.clone(),
                self.file.clone(),
                (span.start as u64).into(),
                (span.end as u64).into(),
            ],
            &span,
        );
        self.emit(
            "lexical",
            vec![occurrence.clone(), scope.clone(), role.into()],
            &span,
        );
        self.emit("spelling", vec![occurrence.clone(), spelling, space], &span);
        if public {
            self.emit("exported", vec![occurrence.clone()], &span);
        }
        Some(occurrence)
    }
}

pub(crate) fn collect(
    parsed: &Parsed,
    extraction: Extraction,
    lang: Language,
    file: Nat,
    intern: impl FnMut(Key) -> Nat,
) -> Report {
    let mut b = Builder {
        file,
        intern,
        source: parsed.source(),
        names: BTreeSet::new(),
        report: Report {
            diagnostics: extraction.diagnostics,
            ..Report::default()
        },
    };
    let declarations: BTreeMap<_, _> = extraction
        .declarations
        .iter()
        .map(|d| ((d.full.start, d.full.end), d))
        .collect();
    let mut owner = BTreeMap::new();
    let mut stack = vec![(parsed.tree().root_node(), None)];
    while let Some((node, parent)) = stack.pop() {
        if node.is_extra() || node.is_error() || node.is_missing() {
            continue;
        }
        let span = node.byte_range();
        if let Some(scope) = parent.as_ref() {
            if let Some(d) = declarations.get(&(span.start, span.end)) {
                if let Some(id) = b.record(
                    scope,
                    d.name.clone(),
                    0,
                    is_type(d.kind),
                    exported(lang, node),
                ) {
                    if is_type(d.kind) {
                        if let Some(body) = node.child_by_field_name("body") {
                            owner.insert(body.id(), id);
                        }
                    }
                }
            }
            if let Some(name) = local_name(node) {
                b.record(scope, name.byte_range(), 0, false, exported(lang, node));
            }
            if matches!(
                node.kind(),
                "identifier"
                    | "type_identifier"
                    | "property_identifier"
                    | "private_property_identifier"
            ) {
                b.record(scope, span.clone(), 1, type_usage(node), false);
            }
        }
        let active = if is_scope(node.kind()) || parent.is_none() {
            let scope = b.declare_scope(node, parent);
            if let Some(id) = owner.remove(&node.id()) {
                b.emit("bodyScope", vec![id, scope.clone()], &span);
            }
            Some(scope)
        } else {
            parent
        };
        stack.extend(
            crate::nodes::children(node)
                .rev()
                .map(|child| (child, active.clone())),
        );
    }
    b.report
}
