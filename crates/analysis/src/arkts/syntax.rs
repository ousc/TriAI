//! ArkTS syntax observations. Decorators are retained as source spans;
//! ordinary name lookup and protocol roles are resolved separately.
use crate::nodes::{self, Call, Extraction, Kind, Member, children, enclosing};
use crate::syntax::{Error, Parsed, Syntax};
use tree_sitter::{Language, Node};

const KINDS: &[&str] = &[
    "program",
    "struct_declaration",
    "method_definition",
    "call_expression",
    "member_expression",
    "decorator",
];
const CALLABLE: &[&str] = &[
    "function_declaration",
    "generator_function_declaration",
    "method_definition",
    "function_expression",
    "arrow_function",
    "generator_function",
];

pub fn load(language: Language) -> Result<Syntax, Error> {
    nodes::load(
        language,
        include_str!("../../grammars/arkts/source.json"),
        KINDS,
    )
}

fn member(node: Node<'_>) -> Option<Member> {
    if node.kind() != "member_expression" || node.has_error() {
        return None;
    }
    Some(Member {
        receiver: node.child_by_field_name("object")?.byte_range(),
        property: node.child_by_field_name("property")?.byte_range(),
    })
}

fn call(node: Node<'_>) -> Option<Call> {
    if node.has_error() {
        return None;
    }
    let target = node.child_by_field_name("function")?;
    let args = node.child_by_field_name("arguments")?;
    let (reference, receiver) = if let Some(access) = member(target) {
        (access.property, Some(access.receiver))
    } else if target.kind() == "identifier" {
        (target.byte_range(), None)
    } else {
        return None;
    };
    let arguments = match args.kind() {
        "arguments" => children(args).map(|n| n.byte_range()).collect(),
        "template_string" => vec![args.byte_range()],
        _ => return None,
    };
    Some(Call {
        full: node.byte_range(),
        reference,
        receiver,
        arguments,
        enclosing: enclosing(node, CALLABLE),
    })
}

pub fn extract(parsed: &Parsed) -> Result<Extraction, Error> {
    nodes::visit(parsed, KINDS, |node, out| match node.kind() {
        "function_declaration" | "generator_function_declaration" => {
            out.declare(node, Kind::Function)
        }
        "class_declaration" | "abstract_class_declaration" => out.declare(node, Kind::Class),
        "interface_declaration" => out.declare(node, Kind::Interface),
        "struct_declaration" => out.declare(node, Kind::Struct),
        "enum_declaration" => out.declare(node, Kind::Enum),
        "method_definition" => out.declare(node, Kind::Method),
        "public_field_definition" => out.declare(node, Kind::Property),
        "type_alias_declaration" => out.declare(node, Kind::TypeAlias),
        "decorator" => out.decorators.push(node.byte_range()),
        "member_expression" => {
            if let Some(access) = member(node) {
                out.members.push(access)
            }
        }
        "call_expression" => {
            if let Some(site) = call(node) {
                out.calls.push(site)
            }
        }
        _ => {}
    })
}
