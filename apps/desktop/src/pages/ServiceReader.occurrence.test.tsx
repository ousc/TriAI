import { selectChoice } from '@/components/ui/selectChoice'
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {createService,type Context,type Outputs} from '../api/contracts'
import {parseRoute} from '../navigation/routes'
import {ServiceReader} from './ServiceReader'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})

const pin={workspace:'w',release:'a'}
const context:Context={...pin,rule_version:'triai/1',targets:['7'],snapshots:['1'],changes:[]}
const bytes=(path:string)=>Array.from(new TextEncoder().encode(path))
const digest=JSON.stringify(['a'.repeat(64)])
const declaration=['1','16','23','decl','0']
function occurrence(slot:unknown=null,path:unknown=bytes('src/main.ets'),site:unknown=declaration,blob=digest){
  return JSON.stringify([JSON.stringify([slot,path]),blob,JSON.stringify(site)])
}
type Hit=Outputs['search']['items'][number]
function hit(label:string,entity:string):Hit{
  return {entity,kind:'occurrence',label,source:'text',score:1}
}
async function search(items:Hit[],mode:'text'|'exact'|'hybrid'='text'){
  const service=createService({protocol:1,async send({id}){
    return {id,result:{...pin,coverage:'complete',next_cursor:null,items}}
  }})
  render(<ServiceReader context={context} service={service} route={{page:'search',context:pin}}/>)
  selectChoice(screen.getByLabelText('检索方式'),mode)
  fireEvent.change(screen.getByLabelText('检索内容'),{target:{value:'resolve'}})
  fireEvent.submit(screen.getByRole('search',{name:'代码检索'}))
  return within(await screen.findByRole('list',{name:'检索候选'})).getAllByRole('listitem')
}

test('detached lexical hits retain the row identity and actions for each repository',async()=>{
  const rows=await search([hit(occurrence(),'317'),hit(occurrence('api',bytes('api/lib.ets')),'508')])
  const labels=['主仓库 · src/main.ets · 16–23 · 声明 · 317 · 词法','依赖仓库 · api/lib.ets · 16–23 · 声明 · 508 · 词法']
  expect(rows).toHaveLength(2)
  rows.forEach((row,i)=>{
    const entry=within(row)
    const label=entry.getByText(labels[i])
    expect(row.textContent).not.toContain('occurrence')
    expect(row.textContent).not.toContain('a'.repeat(64))
    for(const name of ['查看调用','查找引用']){
      const action=entry.getByRole('button',{name})
      expect(action.querySelector('svg')).toBeTruthy()
      expect(action.getAttribute('aria-describedby')).toBe(label.id)
    }
  })
  fireEvent.click(within(rows[1]).getByRole('button',{name:'查找引用'}))
  expect(parseRoute(location.hash)).toEqual({page:'knowledge',context:pin,selection:'508'})
})

test('Unicode paths retain byte offsets for references and calls',async()=>{
  const path=bytes('端/源.cj')
  const rows=await search([
    hit(occurrence(null,path,['1','0','5','ref','0']),'320'),
    hit(occurrence(null,path,['1','0','9','call','0']),'321'),
  ])
  expect(within(rows[0]).getByText('主仓库 · 端/源.cj · 0–5 · 引用 · 320 · 词法')).toBeTruthy()
  expect(within(rows[1]).getByText('主仓库 · 端/源.cj · 0–9 · 调用 · 321 · 词法')).toBeTruthy()
})

test('unknown encodings or ambiguous path, role, digest and range remain unchanged',async()=>{
  const paths=['/src.cj','./file.cj','src/../a.ets','C:\\main.ets','src//main.ets','x\u202e.ets','a.md']
  const labels=[
    '[not JSON','[]',occurrence(''),occurrence(7),occurrence('../api'),
    occurrence(null,[255,...bytes('a.cj')]),occurrence(null,[256,...bytes('a.cj')]),
    ...paths.map(path=>occurrence(null,bytes(path))),
    ...['a'.repeat(64),JSON.stringify(['A'.repeat(64)]),JSON.stringify(['a'.repeat(63)])]
      .map(blob=>occurrence(null,undefined,declaration,blob)),
    ...[['2','1','2','decl','0'],['1','2','2','decl','0'],['1','4','2','decl','0'],
      ['1','01','2','decl','0'],['1',1,2,'ref','0'],['1','0','67108865','decl','0'],
      ['1','1','2','note','0'],['1','1','2','decl','1'],[...declaration,'extra']]
      .map(site=>occurrence(null,undefined,site)),
  ]
  const items=labels.map((label,i)=>hit(label,String(i+400)))
  const rows=await search(items)
  expect(rows.map(row=>row.querySelector('p')?.textContent))
    .toEqual(items.map(item=>item.label+' · occurrence · '+item.entity+' · 词法'))
})

test.each(['exact','hybrid'] as const)('%s mode leaves even syntax labels unchanged',async mode=>{
  const label=occurrence()
  const rows=await search([{...hit(label,'265'),source:mode==='exact'?'exact':'text'}],mode)
  expect(rows[0].querySelector('p')?.textContent)
    .toBe(label+' · occurrence · 265 · '+(mode==='exact'?'精确':'词法'))
})
