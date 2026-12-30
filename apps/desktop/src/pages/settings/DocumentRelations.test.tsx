import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {createService,type Frame} from '../../api/contracts'
import {protocol} from '../../api/generated'
import {DocumentRelations} from './DocumentRelations'

afterEach(cleanup)
const context={workspace:'local-a',release:'first'}
const from='a'.repeat(64),to='b'.repeat(64),trace='c'.repeat(64)
const row={site:'1',from,line:5,to,target_line:42,kind:'definition_use',status:'verified',trace}
const unresolved={...row,site:'2',kind:'grammar_placeholder',to:null,target_line:null,status:'unknown'}
function mount(reply:(request:Frame)=>object){
  const send=vi.fn(async(frame:Frame)=>({id:frame.id,result:reply(frame)}))
  const service=createService({protocol,send})
  const view=render(<DocumentRelations context={context} service={service}/>)
  return {send,service,view}
}
const expand=()=>fireEvent.click(screen.getByRole('button',{name:/查看核对结果/}))
test('reads actual document pages on demand and retains earlier pages without replaying cursors',async()=>{
  const {send,service,view}=mount(frame=>{
    const more=frame.op==='query'&&'cursor' in frame.args.request
    return {...context,result:{op:'document_relations',rows:more?[{...row,site:'3',status:'candidate'}]:[row,unresolved],
      next_cursor:more?null:'next'}}
  })
  expect(send).not.toHaveBeenCalled()
  expand()
  await screen.findByText('本页已核对 1 条 · 未决 1 条')
  expect(send.mock.calls[0][0].args).toEqual({...context,request:{op:'document_relations',limit:8}})
  expect(screen.getByText('语法占位符 · 证据不足')).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:/第 5 行.*第 42 行/}))
  expect(screen.getByText('读取轨迹 SHA-256 · '+trace)).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:'下一页'}))
  await screen.findByText('第 2 页')
  expect(send.mock.calls[1][0].args).toEqual({...context,request:{op:'document_relations',limit:8,cursor:'next'}})
  expect(screen.getByText('定义与使用 · 待核对')).toBeTruthy()
  expect(screen.getByRole('button',{name:'下一页'}).hasAttribute('disabled')).toBe(true)
  fireEvent.click(screen.getByRole('button',{name:'上一页'}))
  expect(screen.getByText('第 1 页')).toBeTruthy()
  expect(send).toHaveBeenCalledTimes(2)
  view.rerender(<DocumentRelations context={{workspace:'local-b',release:'first'}} service={service}/>)
  expect(screen.queryByText('定义与使用 · 已核对')).toBeNull()
  expand()
  await screen.findByText('服务响应与当前请求不匹配。')
  expect(screen.queryByText('定义与使用 · 已核对')).toBeNull()
})
test('distinguishes a valid empty publication from a missing target on a verified result',async()=>{
  const {send}=mount(()=>({...context,result:{op:'document_relations',rows:[],next_cursor:null}}))
  expand()
  await screen.findByText('这个版本还没有文档关联记录。')
  expand()
  send.mockImplementationOnce(async frame=>({id:frame.id,result:{...context,
    result:{op:'document_relations',rows:[{...unresolved,status:'verified'}],next_cursor:null}}}))
  expand()
  await screen.findByText('服务响应与当前请求不匹配。')
})
test('candidates remain pending for both structural paths and list context',async()=>{
  const kinds=['interface_contract','generated_call','intrinsic_mapping','runtime_binding','list_context']
  mount(()=>({...context,result:{op:'document_relations',next_cursor:null,
    rows:kinds.map((kind,i)=>({...row,site:String(i+1),status:'candidate',kind}))}}))
  expand()
  await screen.findByText('本页已核对 0 条 · 未决 5 条')
  for(const label of ['接口约定','隐式调用','编译映射','运行时绑定','列表上下文'])
    expect(screen.getByText(label+' · 待核对')).toBeTruthy()
})

test('source-only verification and exclusions count separately from unresolved and verified results',async()=>{
  const rows=[row,
    {...row,site:'2',kind:'runtime_binding',status:'static_verified'},
    {...row,site:'3',kind:'generated_call',status:'excluded'},
    {...row,site:'4',kind:'interface_contract',status:'unknown'},
    {...row,site:'5',kind:'intrinsic_mapping',status:'candidate'},
    {...row,site:'6',kind:'list_context',status:'candidate'}]
  mount(()=>({...context,result:{op:'document_relations',rows,next_cursor:null}}))
  expand()
  await screen.findByText('本页已核对 1 条 · 已核对源码 1 条 · 已排除 1 条 · 未决 3 条')
  expect(screen.getByText('运行时绑定 · 已核对源码')).toBeTruthy()
  expect(screen.getByText('隐式调用 · 已排除')).toBeTruthy()
  expect(screen.getByText('接口约定 · 证据不足')).toBeTruthy()
  expect(screen.getByText('编译映射 · 待核对')).toBeTruthy()
  expect(screen.queryByText(/已运行|已执行/)).toBeNull()
})

test('protocol separates structural outcomes, list navigation and legacy document evidence',async()=>{
  const check=(kind:string,status:string,missing=false)=>{
    const item={...row,kind,status,...(missing?{to:null,target_line:null}:{})}
    const service=createService({protocol,async send({id}){
      return {id,result:{...context,result:{op:'document_relations',rows:[item],next_cursor:null}}}
    }})
    return service.call('query',{...context,request:{op:'document_relations'}})
  }
  for(const kind of ['interface_contract','generated_call','intrinsic_mapping','runtime_binding']){
    for(const status of ['static_verified','excluded','unknown','candidate']){
      await expect(check(kind,status)).resolves.toBeDefined()
      await expect(check(kind,status,true)).rejects.toThrow('BAD_FRAME')
    }
    for(const status of ['verified','ambiguous'])await expect(check(kind,status)).rejects.toThrow('BAD_FRAME')
  }
  for(const status of ['static_verified','excluded','verified','unknown','ambiguous'])
    await expect(check('list_context',status)).rejects.toThrow('BAD_FRAME')
  for(const status of ['static_verified','excluded'])await expect(check('term',status)).rejects.toThrow('BAD_FRAME')
})
