import type {Tree} from 'web-tree-sitter'
import type {Occurrence} from './grammarSymbols'
import type {bodies} from './usageBody'

type Node=Tree['rootNode']
type Rows=ReturnType<typeof bodies>
const callable=/^(?:function_definition|function_declaration|function_item|generator_function_declaration|generator_function|function_expression|method|method_declaration|method_definition|singleton_method|constructor_declaration|constructor_definition|destructor_declaration|operator_definition|classlessPredicate|memberPredicate|local_function_statement|fn_declaration)$/
const closure=/^(?:lambda|lambda_expression|lambda_literal|arrow_function|function|fun_expression|anonymous_function|anonymous_function_creation_expression|closure_expression|func_literal|function_literal|anonymous_function_expr)$/
const boundary=/^(?:class|class_declaration|class_definition|class_body|interface_declaration|interface_definition|struct_item|impl_item|trait_item|class_specifier|object_definition|parameter_list|formal_parameters|parameters|ERROR)$/
const inBody=/^(?:function_body|body|compound_statement|statement_block|constructor_body|block|arrow_expression_clause)$/
const named=(node:Node)=>node.namedChildren.filter((c):c is Node=>!!c)

function elixirDef(node:Node){
  return node.type==='call'&&/^(?:def|defp|defmacro)$/.test(node.childForFieldName('target')?.text??'')
}

// Resolve each declaration's executable region before assigning invocations.
// Parameters, nested definitions and anonymous functions are ownership barriers.
function regions(start:Node,grammar:string):Node[]{
  for(let n:Node|null=start;n;n=n.parent){
    if(boundary.test(n.type))return []
    if(grammar==='dart'&&/^(?:function_signature|method_signature|constructor_signature)$/.test(n.type)){
      const next=n.nextNamedSibling
      return next?.type==='function_body'?[next]:[]
    }
    if(grammar==='elixir'&&elixirDef(n)){
      const block=named(n).find(c=>c.type==='do_block')
      if(block)return [block]
      const args=named(n).find(c=>c.type==='arguments')
      return args?named(args).filter(c=>c.type==='keywords'):[]
    }
    if(grammar==='elisp'&&n.type==='function_definition'){
      const params=n.childForFieldName('parameters')
      return params?named(n).filter(c=>c.startIndex>=params.endIndex):[]
    }
    if(/^(?:variable_declarator|binding|let_binding|let_binding_declaration)$/.test(n.type)){
      const value=n.childForFieldName('value')??n.childForFieldName('body')
      if(!value)return []
      if(grammar==='ocaml'&&named(n).some(c=>c.type==='parameter'))return [value]
      if(!closure.test(value.type)&&value.type!=='function_expression')return []
      const expr=value.childForFieldName('body')??value.lastNamedChild
      return expr?[expr]:[]
    }
    if(callable.test(n.type)||(grammar==='elm'&&n.type==='value_declaration')){
      const body=n.childForFieldName('body')??n.childForFieldName('definition')??named(n).find(c=>inBody.test(c.type))
      return body&&start.endIndex<=body.startIndex?[body]:[]
    }
  }
  return []
}

export function bodyGraph(tree:Tree,items:Occurrence[],grammar:string,path:string):Rows{
  const byRegion=new Map<number,Rows[number]>()
  const rows:Rows=[]
  const root=tree.rootNode
  function at(item:Occurrence){
    const start={row:item.line-1,column:item.column-1}
    return root.namedDescendantForPosition(start,{row:start.row,column:start.column+item.name.length})
  }
  for(const item of items){
    if(item.kind!=='declaration')continue
    const token=at(item)
    if(!token)continue
    const blocks=regions(token,grammar)
    if(!blocks.length)continue
    const {name,line,column}=item
    const row={head:{name,line,column},calls:[]}
    rows.push(row)
    for(const block of blocks)byRegion.set(block.id,row)
  }
  for(const item of items){
    if(item.kind!=='call')continue
    for(let n=at(item);n;n=n.parent){
      const row=byRegion.get(n.id)
      if(row){
        row.calls.push({symbol:item.name,line:item.line,column:item.column,path})
        break
      }
      if(boundary.test(n.type)||callable.test(n.type)||closure.test(n.type)||
         (grammar==='elixir'&&elixirDef(n)))break
    }
  }
  return rows
}
