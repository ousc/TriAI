// @vitest-environment node
import {beforeEach,expect,test,vi} from 'vitest'
import {entry} from '../documents/library'
import type {ManualLink} from '../documents/linkStore'
import {selectionTools} from './selectionTools'

const history:ManualLink[]=[]
vi.mock('../documents/linkStore',async original=>({
  ...await original<typeof import('../documents/linkStore')>(),
  links:async(scope:string,row?:ManualLink)=>{
    if(row)history.push(row)
    return history.filter(r=>r.scope===scope)
  },
}))
beforeEach(()=>{history.length=0})

async function fixture(name='guide.md',destination='api.cj'){
  const file=await entry(name,'Guide\nRead this section.\n')
  let target=await entry(destination,'API\nfunc lookup() {}')
  const commit='1'.repeat(40),scope=JSON.stringify(['repo',commit])
  const controller=new AbortController()
  const approve=vi.fn(async()=>true)
  const context={scope,file,paths:[name,destination],load:async(path:string)=>path===name?file:target,
    selection:{from:6,to:10,start:2,end:2,quote:'Read'}}
  const invoke=selectionTools(context,'builtin',approve)
  const call=(action:string,args:Record<string,unknown>)=>invoke(action,args,controller.signal)
  return {approve,controller,call,scope,read:()=>call('source.read',{path:destination,start:2,end:2}),
    save:()=>call('source.link',{handle:'span-1',kind:'引用'}),
    replace:async()=>{target=await entry(destination,'different\nfunc lookup() {}')}}
}

test.each([['spec.md','guide.md'],['spec.md','code.cj'],['code.cpp','spec.md']])(
  'confirms and reads back a pinned %s → %s reference',async(name,target)=>{
    const f=await fixture(name,target)
    expect(await f.read()).toMatchObject({handle:'span-1'})
    expect(await f.save()).toMatchObject({saved:true,origin:'agent'})
    expect(history).toHaveLength(1)
    expect(history[0]).toMatchObject({origin:'agent',provider:'builtin',scope:f.scope,
      from:{path:name,start:2,end:2},to:{path:target,start:2,end:2},selections:[{from:6,to:10}]})
    expect(await f.call('source.links',{})).toMatchObject({items:[{id:history[0].id,origin:'agent'}]})
    expect(f.approve).toHaveBeenCalledTimes(3)
    expect(await f.save()).toHaveProperty('error')
    expect(history).toHaveLength(1)
  })
test('rejects other scopes, unauthorized paths and forged targets without a prompt',async()=>{
  const f=await fixture()
  expect(await f.call('source.read',{path:'../x',start:1,end:1})).toHaveProperty('error')
  expect(await f.call('source.list',{commit:'2'.repeat(40)})).toHaveProperty('error')
  expect(await f.save()).toHaveProperty('error')
  expect(await f.call('repository.remove',{})).toHaveProperty('error')
  expect(f.approve).not.toHaveBeenCalled()
  expect(history).toHaveLength(0)
})
test('revalidates target digest after approval and refuses changed content',async()=>{
  const f=await fixture()
  await f.read()
  f.approve.mockImplementationOnce(async()=>{await f.replace();return true})
  await expect(f.save()).rejects.toThrow('片段已变化')
  expect(history).toHaveLength(0)
})
test('denial stops additional prompts and write attempts for the turn',async()=>{
  const f=await fixture()
  await f.read()
  f.approve.mockResolvedValueOnce(false)
  expect(await f.save()).toHaveProperty('error')
  expect(await f.save()).toHaveProperty('error')
  expect(f.approve).toHaveBeenCalledTimes(2)
  expect(history).toHaveLength(0)
})
test('revocation during approval prevents writes',async()=>{
  const f=await fixture()
  await f.read()
  f.approve.mockImplementationOnce(async()=>{f.controller.abort();return true})
  await expect(f.save()).rejects.toThrow()
  expect(history).toHaveLength(0)
})

async function searchFixture(){
  const file=await entry('spec.md','请参考算术表达式。')
  const chapter=await entry('Chapter_04_Expressions.md',
    '# 表达式:en{Expressions}:\n'+ '\n'.repeat(2262)+
    '## 算术表达式:en{Arithmetic Expressions}:\n\n整数的溢出\n根据策略处理。\n\n:::en\nOverflow depends on the policy.\n:::')
  const context={file,scope:JSON.stringify(['repo','a'.repeat(40)]),
    selection:{from:0,to:file.md.length,start:1,end:1},paths:[file.name,chapter.name],
    load:async(name:string)=>name===file.name?file:chapter}
  return {context,chapter}
}
test('finds a distant section and reads back exactly its pinned original line',async()=>{
  const {context,chapter}=await searchFixture()
  const signal=new AbortController().signal
  const invoke=selectionTools(context,'codex',async()=>true)
  const result=await invoke('source.search',{query:'算术表达式',limit:1},signal)
  expect(result).toMatchObject({local:[{path:chapter.name,commit:'a'.repeat(40),start:2264,end:2264,
    title:'算术表达式',kind:'heading'}],external:null})
  expect(await invoke('source.link',{handle:'span-1',kind:'引用'},signal)).toHaveProperty('error')
  expect(await invoke('source.read',{path:chapter.name,start:2264,end:2264},signal))
    .toMatchObject({text:'## 算术表达式:en{Arithmetic Expressions}:',handle:'span-1'})
  expect(await invoke('source.link',{handle:'span-1',kind:'引用'},signal)).toMatchObject({saved:true,to:{start:2264}})
})
test('searches translated headings and multiline paragraphs without changing source coordinates',async()=>{
  const {context,chapter}=await searchFixture()
  const invoke=selectionTools(context,'claude',async()=>true)
  const search=(query:string,language:string)=>invoke('source.search',{query,language,path:'Chapter_'},new AbortController().signal)
  expect(await search('arithmetic EXPRESSIONS','en')).toMatchObject({local:[{path:chapter.name,start:2264,title:'Arithmetic Expressions',language:'en'}]})
  expect(await search('策略 溢出','zh')).toMatchObject({local:[{start:2266,end:2267,kind:'paragraph',text:'整数的溢出\n根据策略处理。'}]})
  expect(await search('overflow policy','en')).toMatchObject({local:[{start:2270,end:2270,kind:'paragraph'}]})
  expect(await search('overflow policy','zh')).toMatchObject({local:[]})
})
test('workspace search and cross operations honor approval, scope and revocation',async()=>{
  const {context}=await searchFixture(),controller=new AbortController()
  const approve=vi.fn(async()=>true)
  const search=vi.fn(async()=>({items:['external']})),cross=vi.fn(async()=>({ok:true}))
  const invoke=selectionTools({...context,search,cross},'codex',approve)
  const signal=controller.signal
  expect(await invoke('source.search',{query:'x',commit:'f'.repeat(40)},signal)).toHaveProperty('error')
  expect(approve).not.toHaveBeenCalled()
  expect(await invoke('source.search',{query:'x',repo:'compiler'},signal)).toMatchObject({local:[],external:{items:['external']}})
  expect(search).toHaveBeenCalledWith('x',signal,'compiler')
  expect(await invoke('source.targets',{},signal)).toMatchObject({ok:true})
  expect(cross).toHaveBeenCalledWith('source.targets',{},signal)
  approve.mockResolvedValueOnce(false)
  expect(await invoke('source.relate',{handle:'candidate'},signal)).toHaveProperty('error')
  expect(await invoke('source.inspect',{},signal)).toHaveProperty('error')
  expect(cross).toHaveBeenCalledTimes(1)
  controller.abort()
  await expect(invoke('source.search',{query:'x'},signal)).rejects.toThrow()
})
