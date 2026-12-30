import type {Tree} from 'web-tree-sitter'

type Node=Tree['rootNode']
export type Occurrence={name:string;line:number;column:number;kind:'declaration'|'call'|'occurrence';typeUse?:boolean}

const declarations=new Set((
  'function_definition function_definition_statement local_function_definition_statement function_declaration function_signature function_item function_signature_item function_declaration_left '+
  'generator_function_declaration generator_function function_expression named_function function_clause '+
  'method method_declaration method_definition method_signature method_spec abstract_method_signature singleton_method '+
  'constructor_declaration constructor_definition local_function_statement destructor_declaration '+
  'class class_definition class_declaration class_specifier interface_declaration interface_definition '+
  'struct_item struct_specifier struct_declaration struct_definition union_item union_specifier union_declaration '+
  'enum_specifier enum_item enum_declaration enum_definition record_declaration record_struct_declaration '+
  'trait_item trait_definition trait_declaration protocol_declaration object_declaration object_definition '+
  'type_alias_declaration type_spec type_item type_definition type_binding contract_declaration library_declaration '+
  'predicate_declaration predicate_definition predicate module_definition module_declaration '+
  'abstract_class_declaration class_interface class_implementation defun defmacro fn_declaration '+
  'classlessPredicate memberPredicate operator_definition function_def component_named_def component_named_definition'
).split(' '))
const calls=new Set((
  'call call_expression call_expr function_call function_call_expression function_call_expr method_invocation '+
  'invocation_expression method_call member_call_expression nullsafe_member_call_expression scoped_call_expression '+
  'application_expression apply_expression new_expression object_creation_expression constructor_invocation '+
  'call_or_unqual_agg_expr message_expression command predicate_call predicate_call_expression operator_application bound_op bound_op_call'
).split(' '))
const identifiers=/^(?:(?:[a-z_]+_)?identifier|name|simple_name|field_name|value_name|type_name|value_pattern|command_name|lower_case_identifier|upper_case_identifier|constant|symbol|ident|id|operator_name|name_ref|identifier_ref|user_defined_identifier|variable_name|property_name|function_name|predicateName|literalId)$/i
const word=/^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u
const skip=/comment|(?:^|_)(?:string|char|character|regex|regexp|heredoc|template_string|quoted_content|quoted_string|raw_string|raw_text|docstring)(?:$|_)|^preproc_arg$/
const argumentsNode=/argument|parameter|type_arguments|type_parameters|call_suffix|function_body|block|statement/
const children=(node:Node)=>node.namedChildren.filter((child):child is Node=>!!child)
function field(node:Node,...names:string[]){
  for(const key of names){
    const item=node.childForFieldName(key)
    if(item)return item
  }
}

// Follow only the callee or declaration head. Never walk into arguments
// to invent a name for a computed call such as factory()(value).
function head(node:Node|undefined,depth=0):Node|undefined{
  if(!node||depth>16||node.isMissing||skip.test(node.type))return
  // A qualified_identifier spans scope separators too. Anchor the role on its name.
  if(node.type==='qualified_identifier')return head(field(node,'name'),depth+1)
  if(identifiers.test(node.type)||node.type==='word')return node
  if(calls.has(node.type)||argumentsNode.test(node.type))return
  const inner=field(node,'name','property','field','declarator','attribute','selector','function')
  if(inner)return head(inner,depth+1)
  const parts=children(node).filter(c=>!argumentsNode.test(c.type)&&!skip.test(c.type))
  if(parts.length===1||/qualified|member|navigation|access|selector|path|scoped|dot_index|generic|dotted|expression_name/.test(node.type))
    return head(parts.at(-1),depth+1)
}

export function extractTree(tree:Tree,body:string,grammar:string):Occurrence[]{
  const targets=new Map<number,Occurrence>()
  const write=(node:Node|undefined,kind:Occurrence['kind'])=>{
    if(!node||node.isMissing)return
    const from=node.startIndex,to=node.endIndex
    if(to<=from||to-from>256||to>body.length)return
    const name=body.slice(from,to)
    if(!word.test(name))return
    const old=targets.get(from)
    if(old&&(kind==='occurrence'||old.kind==='declaration'))return
    const {row,column}=node.startPosition
    const item:Occurrence={name,line:row+1,column:column+1,kind}
    if(kind==='occurrence'&&/^(?:type_identifier|type_name)$/.test(node.type))item.typeUse=true
    targets.set(from,item)
  }
  const pending:Node[]=[tree.rootNode]
  while(pending.length){
    const node=pending.pop()!
    const type=node.type
    if(node.isMissing||skip.test(type))continue
    const parts=children(node)
    for(let j=parts.length-1;j>=0;j--)pending.push(parts[j])
    if(identifiers.test(type))write(node,'occurrence')
    if(declarations.has(type)){
      const candidate=field(node,'name','declarator','identifier','predicate','operator')??
        parts.find(n=>identifiers.test(n.type)||/^(function_declarator|pointer_declarator|function_name|identifier_list)$/.test(n.type))
      write(head(candidate),'declaration')
    }
    if(type==='function_declarator'&&/^(c|cpp|objc)$/.test(grammar)){
      const item=field(node,'declarator')
      if(item?.type!=='parenthesized_declarator')write(head(item),'declaration')
    }
    if(type==='variable_declarator'||type==='let_binding'||type==='let_binding_declaration'||type==='binding'){
      const value=field(node,'value','body')??parts.at(-1)
      if(value&&/^(arrow_function|function_expression|function|lambda|fun_expression)$/.test(value.type))
        write(head(field(node,'name','pattern')??parts[0]),'declaration')
    }
    if(type==='let_binding'&&grammar==='ocaml'&&parts.some(child=>child.type==='parameter'))
      write(head(field(node,'pattern')??parts[0]),'declaration')
    if(calls.has(type)){
      const candidate=field(node,'name','function','method','selector','constructor','target','type','operator')??parts[0]
      if(grammar==='elixir'&&candidate&&/^(def|defp|defmacro|defmodule)$/.test(candidate.text)){
        const signature=parts.find(n=>n.type==='arguments')?.namedChild(0)
        if(signature)write(head(field(signature,'target')??signature),'declaration')
      }else write(head(candidate),'call')
    }
    if(grammar==='elisp'&&type==='list'&&parts[0]?.type==='symbol'){
      // Parameter lists and executable lists have the same node type.
      if(node.parent?.childForFieldName('parameters')?.id===node.id)continue
      if(['defun','defmacro','cl-defun'].includes(parts[0].text))write(head(parts[1]),'declaration')
      else write(parts[0],'call')
    }
    if(grammar==='dart'){
      if(type==='selector'&&parts.some(child=>child.type==='argument_part'))write(head(node.previousNamedSibling??undefined),'call')
      if(type==='constructor_signature')write(head(parts[0]),'declaration')
    }
  }
  return [...targets.entries()].sort(([a],[b])=>a-b).map(([,item])=>item)
}
