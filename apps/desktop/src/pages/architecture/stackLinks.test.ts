import {describe,it,expect} from 'vitest'
import type {StackHierarchy} from './stackModel'
import {conditionalLinks} from './stackLinks'

const input=[
  'if(ENABLE_FEATURE)',
  'set(unit client)',
  'add_library(${unit} SHARED main.c)',
  'target_link_directories(${unit} PRIVATE ${ROOT}/engine/lib)',
  'set(option module)',
  'if(WIN32)',
  'set(option -L/other -l:module.dll.a)',
  'endif()',
  'target_link_libraries(${unit} ${option})',
  'endif()',
].join('\n')
const declaration='if(BUILD)\nadd_library(module SHARED foo.cpp)\nendif()'
function links(file=input,provider=declaration,commit='abc'){
  const roots=['client','engine']
  const tree={roots,nodes:new Map(roots.map(path=>[path,{path,files:[path+'/CMakeLists.txt']}])),shared:new Map()} as unknown as StackHierarchy
  return conditionalLinks('r',commit,{'r/abc/client/CMakeLists.txt':file,'r/abc/engine/CMakeLists.txt':provider},tree)
}
describe('conditional linking evidence',()=>{
  it('retains the user, search path, alternate assignment, provider and guards',()=>{
    const [edge]=links()
    expect(edge).toMatchObject({source:'client',target:'engine',name:'module'})
    expect(edge.sources.filter(s=>s.path.startsWith('client/')).map(s=>s.line).sort()).toEqual([1,2,3,4,5,6,7,9])
    expect(edge.sources.filter(s=>s.path.startsWith('engine/')).map(s=>s.line)).toEqual([1,2])
  })
  it('excludes a name-only match, a mismatched revision, a commented command or ambiguous provider',()=>{
    expect(links(input.replace('/engine/','/other/'))).toEqual([])
    expect(links(input,declaration,'def')).toEqual([])
    expect(links(input.replace('target_link_libraries','# target_link_libraries'))).toEqual([])
    expect(links(input,declaration+'\n'+declaration)).toEqual([])
    expect(links(input.replace('set(option module)','set(option ${not_known})'))).toEqual([])
  })
})
