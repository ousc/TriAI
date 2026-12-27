//! Extraction for the MIT grammar pinned in grammars/cangjie/source.json.
use crate::nodes::{self, Call, Extraction, Kind, Member, children, enclosing};
use crate::syntax::{Error, Parsed, Syntax};
use tree_sitter::{Language, Node};

const KINDS: &[&str] = &[
    "source_file",
    "function_definition",
    "postfix_expression",
    "call_suffix",
    "value_argument",
];
const CALLABLE: &[&str] = &[
    "function_definition",
    "operator_function_definition",
    "main_definition",
    "lambda_expression",
];

pub fn load(language: Language) -> Result<Syntax, Error> {
    nodes::load(
        language,
        include_str!("../../grammars/cangjie/source.json"),
        KINDS,
    )
}

// A member expression can be parsed as a qualified user_type or a nested
// postfix_expression. Only a direct dot identifies the receiver boundary.
// Never descend through another call to guess a callee for a returned value.
fn member(node: Node<'_>) -> Option<Member> {
    if !matches!(node.kind(), "postfix_expression" | "user_type") || node.has_error() {
        return None;
    }
    let dot = (0..node.child_count())
        .rev()
        .filter_map(|i| node.child(i))
        .find(|n| n.kind() == ".")?;
    let name =
        children(node).find(|n| n.start_byte() >= dot.end_byte() && n.kind() == "identifier")?;
    let receiver = children(node)
        .rev()
        .find(|n| n.end_byte() <= dot.start_byte())?;
    Some(Member {
        receiver: node.start_byte()..receiver.end_byte(),
        property: name.byte_range(),
    })
}

fn call(node: Node<'_>) -> Option<Call> {
    if node.has_error() {
        return None;
    }
    let suffix = children(node).find(|n| n.kind() == "call_suffix")?;
    let target = children(node)
        .take_while(|n| n.end_byte() <= suffix.start_byte())
        .find(|n| n.kind() != "type_arguments")?;
    let (reference, receiver) = if let Some(access) = member(target) {
        (access.property, Some(access.receiver))
    } else if target.kind() == "identifier" {
        (target.byte_range(), None)
    } else if target.kind() == "user_type" {
        (
            children(target)
                .find(|n| n.kind() == "identifier")?
                .byte_range(),
            None,
        )
    } else {
        return None;
    };
    Some(Call {
        full: node.byte_range(),
        reference,
        receiver,
        arguments: children(suffix)
            .filter(|arg| arg.kind() == "value_argument")
            .map(|arg| arg.byte_range())
            .collect(),
        enclosing: enclosing(node, CALLABLE),
    })
}

pub fn extract(parsed: &Parsed) -> Result<Extraction, Error> {
    nodes::visit(parsed, KINDS, |node, out| match node.kind() {
        "function_definition" => {
            let is_method = node.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    "class_body" | "struct_body" | "interface_body" | "enum_body" | "extend_body"
                )
            });
            out.declare(
                node,
                if is_method {
                    Kind::Method
                } else {
                    Kind::Function
                },
            );
        }
        "class_definition" => out.declare(node, Kind::Class),
        "interface_definition" => out.declare(node, Kind::Interface),
        "enum_definition" => out.declare(node, Kind::Enum),
        "struct_definition" => out.declare(node, Kind::Struct),
        "property_definition" => out.declare(node, Kind::Property),
        "type_alias" => out.declare(node, Kind::TypeAlias),
        "postfix_expression" => {
            if let Some(site) = call(node) {
                out.calls.push(site)
            } else if let Some(access) = member(node) {
                out.members.push(access)
            }
        }
        "user_type"
            if node
                .parent()
                .is_some_and(|p| p.kind() == "postfix_expression") =>
        {
            if let Some(access) = member(node) {
                out.members.push(access)
            }
        }
        _ => {}
    })
}
