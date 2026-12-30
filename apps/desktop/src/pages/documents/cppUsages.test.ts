// @vitest-environment node
import {it,expect} from 'vitest'
import {filterCppUsages} from './cppUsages'
import type {Usage} from './Usages'

const hits:Usage[]=['void Box::reset() {}','void Bag::reset() {}','void run(){ Box::reset(); }','void f(){ p.reset(); }','void g(){ q.reset(); }'].map((text,i)=>({
  text,path:i<2?'lib.cpp':'app.cpp',line:i<2?i+1:i-1,column:text.indexOf('reset')+1,kind:i<2?'declaration':'call',
}))
function find(i:number){
  const path=hits[i].path
  const md=hits.filter(h=>h.path===path).map(h=>h.text).join('\n')
  return filterCppUsages({items:hits,truncated:false},{name:path,md,digest:''},{...hits[i],symbol:'reset'}).items
}
it('keeps scoped navigation separate from sibling declarations and unknown receivers',()=>{
  expect(find(0)).toEqual([hits[0],hits[2]])
  expect(find(2)).toEqual([hits[0],hits[2]])
  expect(find(3)).toEqual([hits[3]])
})
