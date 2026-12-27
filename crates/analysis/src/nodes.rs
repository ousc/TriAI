//! Byte observations for R13, R14 and R21. This layer never decides whether
//! a name binds, a receiver is unique, or an argument fills a formal slot.
use crate::contract::Diagnostic;
use crate::syntax::{Error, Parsed, Syntax, Version};
use std::ops::Range;
use tree_sitter::{Language, Node};

pub type Span = Range<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Function,
    Method,
    Class,
    Struct,
    Interface,
    Enum,
    Property,
    TypeAlias,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub kind: Kind,
    pub name: Span,
    pub full: Span,
    pub annotation: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub receiver: Span,
    pub property: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub full: Span,
    pub reference: Span,
    pub receiver: Option<Span>,
    /// Zero-based position in the original call, before argument expansion.
    pub arguments: Vec<Span>,
    /// Nearest callable's whole source range, including anonymous functions.
    pub enclosing: Option<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    pub version: Version,
    pub declarations: Vec<Declaration>,
    pub calls: Vec<Call>,
    pub members: Vec<Member>,
    pub decorators: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(serde::Deserialize)]
struct Lock<'a> {
    commit: &'a str,
    abi: usize,
}

pub(crate) fn load(language: Language, lock: &str, kinds: &[&str]) -> Result<Syntax, Error> {
    let pin: Lock<'_> = serde_json::from_str(lock).map_err(|_| Error::Load)?;
    check(&language, kinds)?;
    Syntax::load(language, pin.commit, pin.abi)
}

fn check(language: &Language, kinds: &[&str]) -> Result<(), Error> {
    for kind in kinds {
        let id = language.id_for_node_kind(kind, true);
        if id == 0 || language.node_kind_for_id(id) != Some(*kind) {
            return Err(Error::Load);
        }
    }
    Ok(())
}

pub(crate) fn visit(
    parsed: &Parsed,
    kinds: &[&str],
    mut observe: impl FnMut(Node<'_>, &mut Extraction),
) -> Result<Extraction, Error> {
    check(&parsed.tree().language(), kinds)?;
    let mut result = Extraction {
        version: parsed.version().clone(),
        declarations: Vec::new(),
        calls: Vec::new(),
        members: Vec::new(),
        decorators: Vec::new(),
        diagnostics: parsed.diagnostics().to_vec(),
    };
    let mut walk = parsed.tree().walk();
    loop {
        let node = walk.node();
        if !node.is_extra() && !node.is_error() && !node.is_missing() {
            if node.is_named() {
                observe(node, &mut result);
            }
            if walk.goto_first_child() {
                continue;
            }
        }
        while !walk.goto_next_sibling() {
            if !walk.goto_parent() {
                return Ok(result);
            }
        }
    }
}

pub(crate) fn children(node: Node<'_>) -> impl DoubleEndedIterator<Item = Node<'_>> {
    (0..node.named_child_count())
        .filter_map(move |i| node.named_child(i))
        .filter(|n| !n.is_extra() && !n.is_missing() && !n.is_error())
}

pub(crate) fn enclosing(node: Node<'_>, kinds: &[&str]) -> Option<Span> {
    std::iter::successors(node.parent(), |p| p.parent())
        .find(|p| kinds.contains(&p.kind()))
        .map(|p| p.byte_range())
}

impl Extraction {
    pub(crate) fn declare(&mut self, node: Node<'_>, kind: Kind) {
        let name = match node.kind() {
            // The locked Cangjie grammar has no "name" field on aliases.
            "type_alias" => children(node).find(|n| n.kind() == "identifier"),
            _ => node.child_by_field_name("name"),
        };
        let Some(name) = name.filter(|n| !n.has_error() && !n.is_missing()) else {
            return;
        };
        let annotation = node
            .child_by_field_name("return_type")
            .or_else(|| node.child_by_field_name("type"))
            .filter(|n| !n.has_error() && !n.is_missing())
            .map(|n| n.byte_range());
        self.declarations.push(Declaration {
            kind,
            name: name.byte_range(),
            full: node.byte_range(),
            annotation,
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unrelated_grammar_even_if_abi_matches() {
        assert!(matches!(
            crate::arkts::syntax::load(tree_sitter_json::LANGUAGE.into()),
            Err(crate::syntax::Error::Load)
        ));
        assert!(matches!(
            crate::cangjie::syntax::load(tree_sitter_json::LANGUAGE.into()),
            Err(crate::syntax::Error::Load)
        ));
    }
}
