import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {BrowserCatalog} from './Catalog'
import {readCatalog,writeCatalog} from './storage'

beforeEach(()=>{
  // TanStack reads layout synchronously before ResizeObserver's first callback.
  vi.spyOn(Element.prototype,'clientHeight','get').mockImplementation(function(this:HTMLElement){
    return this.getAttribute('role')==='list'?600:56
  })
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
})
afterEach(()=>{cleanup();vi.restoreAllMocks();vi.unstubAllGlobals();localStorage.clear()})

test('the empty view opens add, then the catalog filters, switches views and removes only selected entries',async()=>{
  const request=vi.fn(async(path:string)=>{
    if(path!=='/__triai/local')throw Error('Unexpected request '+path)
    return {ok:true,json:async()=>({result:[]})}
  })
  vi.stubGlobal('fetch',request)
  const onAdd=vi.fn()
  const props={onAdd,view:'repositories',save:(rows:ReturnType<typeof readCatalog>)=>{writeCatalog(rows);return true}}
  const page=render(<BrowserCatalog {...props} rows={[]}/>)
  const button=(name:string)=>screen.getByRole('button',{name})
  fireEvent.click(button('添加仓库'))
  expect(onAdd).toHaveBeenCalledOnce()
  writeCatalog(['alpha','beta'].map(name=>({name,url:'https://example.org/'+name,branches:['main']})))
  page.rerender(<BrowserCatalog {...props} rows={readCatalog()}/>)
  expect(await screen.findAllByText('未关联仓库副本')).toHaveLength(2)
  expect(screen.queryByText('来源')).toBeNull()
  fireEvent.click(button('卡片'))
  fireEvent.change(screen.getByLabelText('搜索仓库'),{target:{value:'alpha'}})
  expect(screen.getAllByRole('listitem')).toHaveLength(1)
  fireEvent.click(screen.getByLabelText('全选'))
  fireEvent.click(button('移除所选'))
  expect(readCatalog()).toHaveLength(2)
  fireEvent.click(button('确认移除'))
  expect(readCatalog().map(row=>row.name)).toEqual(['beta'])
  expect(request.mock.calls.map(([path])=>path)).toEqual(['/__triai/local'])
})

function localCatalog(granted:boolean,tracked='dev'){
  const name='runtime',branch='dev',commit='b'.repeat(40)
  const repo={name,branches:[{name:'main',commit:'a'.repeat(40)},{name:branch,commit}]}
  const onIndex=vi.fn()
  const request=vi.fn(async(path:string,options:RequestInit)=>{
    const response=(result:unknown)=>({ok:true,json:async()=>({result})})
    switch(path){
      case '/__triai/local':return response(granted?[repo]:[])
      default:throw Error('Unexpected request '+path+' '+options.method)
    }
  })
  vi.stubGlobal('fetch',request)
  render(<BrowserCatalog view="repositories" rows={[{name,url:null,branches:[tracked]}]}
    onIndex={onIndex} onAdd={vi.fn()} save={()=>true}/>)
  return {request,onIndex,name,branch}
}

test('an unbound manifest name cannot prompt for a directory or authorize access',async()=>{
  const {request,onIndex,name}=localCatalog(false)
  await screen.findByText('未关联仓库副本')
  expect(screen.queryByRole('button',{name:/选择目录|授权目录|授权并索引|构建索引/})).toBeNull()
  expect(screen.queryByRole('button',{name:'浏览源码 '+name})).toBeNull()
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(request.mock.calls.map(([path])=>path)).not.toContain('/__triai/authorize')
  expect(request.mock.calls.map(([path])=>path)).not.toContain('/__triai/pick')
  expect(onIndex).not.toHaveBeenCalled()
})

test('a restored grant builds directly without selecting or authorizing again',async()=>{
  const {request,onIndex,name,branch}=localCatalog(true)
  fireEvent.click(await screen.findByRole('button',{name:'构建索引'}))
  expect(request).toHaveBeenCalledWith('/__triai/local',expect.objectContaining({
    method:'POST',body:JSON.stringify({tracked:[{name,branches:[branch]}]}),
  }))
  expect(onIndex.mock.calls).toEqual([[name,branch]])
  expect(request.mock.calls.map(([path])=>path)).not.toContain('/__triai/pick')
  expect(request.mock.calls.map(([path])=>path)).not.toContain('/__triai/authorize')
})

test('a missing tracked branch never falls back to picking the directory or indexing another branch',async()=>{
  const {request,onIndex}=localCatalog(true,'release')
  await screen.findByText('未找到跟踪分支')
  expect(screen.queryByRole('button',{name:/选择目录|授权目录|授权并索引|构建索引/})).toBeNull()
  expect(request.mock.calls.every(([path])=>path==='/__triai/local')).toBe(true)
  expect(onIndex).not.toHaveBeenCalled()
})

test('editing a tracked scope can return all branches to the complete repository',async()=>{
  const commit='a'.repeat(40)
  const [row]=writeCatalog([{name:'large',url:null,branches:['main','dev'],includeDirs:['llvm','lldb']}])
  vi.stubGlobal('fetch',vi.fn().mockResolvedValue({ok:true,json:async()=>({result:[{...row,branches:row.branches.map(name=>({name,commit}))}]})}))
  const apply=vi.fn().mockResolvedValue(undefined)
  render(<BrowserCatalog rows={[row]} onScope={apply} onAdd={()=>{}} view="repositories"
    jobs={row.branches.map(branch=>({name:row.name,commit,branch,status:'done',step:'',files:12,approvedFiles:0}))}
    save={next=>{writeCatalog(next);return true}}/>)
  await screen.findByText('已索引 · 12 个文件')
  fireEvent.click(screen.getByLabelText('选择 large'))
  fireEvent.click(screen.getByRole('button',{name:/索引目录/}))
  const input=screen.getByLabelText('目录列表') as HTMLTextAreaElement
  expect(input.value).toBe('llvm\nlldb')
  fireEvent.change(input,{target:{value:''}})
  fireEvent.click(screen.getByRole('button',{name:'保存范围'}))
  await screen.findByText('索引范围已更新')
  expect(apply).toHaveBeenCalledWith(row,[])
  expect(readCatalog()).toEqual([{name:'large',url:null,branches:['main','dev']}])
})
