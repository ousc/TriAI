import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {BrowserAdd} from './Add'

beforeEach(()=>{
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('fetch',vi.fn().mockResolvedValue({ok:true,json:async()=>({result:true})}))
})
afterEach(()=>{cleanup();vi.unstubAllGlobals()})
const url='https://example.com/team/app.git'
function paste(value:string,onAuthorized=vi.fn()){
  const save=vi.fn()
  render(<BrowserAdd rows={[{name:'应用',url,branches:['main']}]} save={save} onAuthorized={onAuthorized} close={()=>{}}/>)
  fireEvent.paste(screen.getByRole('table',{name:'仓库清单'}),{clipboardData:{getData:()=>value}})
  return save
}
test('merges pasted branches with saved entries without replacing aliases',async()=>{
  const onAuthorized=vi.fn()
  const save=paste(url+'\tdev\ngit@example.com:lib.git',onAuthorized)
  expect(screen.getByText('选择目录')).toBeTruthy()
  expect(screen.getByText('扫描父目录')).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:/添加并构建/}))
  await vi.waitFor(()=>expect(save).toHaveBeenCalledOnce())
  expect(fetch).toHaveBeenCalledWith('/__triai/authorize',expect.objectContaining({
    body:JSON.stringify({items:[],remotes:[{name:'应用',url,branches:['dev']},
      {name:'lib',url:'git@example.com:lib.git',branches:['main']}]})
  }))
  expect(onAuthorized).toHaveBeenCalledWith([{name:'应用',url,branch:'dev'},
    {name:'lib',url:'git@example.com:lib.git',branch:'main'}])
  expect(save).toHaveBeenCalledWith([{name:'应用',url,branches:['main','dev']},
    {name:'lib',url:'git@example.com:lib.git',branches:['main']}])
})
test.each([url,url.slice(0,-4)+'\tmain',url+'\t../bad','ssh://person@example.com/app.git\tmain','https://token@example.com/app.git\tmain'])('invalid browser manifest row %s',value=>{
  const save=paste(value)
  fireEvent.click(screen.getByRole('button',{name:/添加并构建/}))
  expect(save).not.toHaveBeenCalled()
})
test('imports only new branches and reports skipped rows',async()=>{
  const save=paste(url+'\tdev')
  const file={size:120,text:async()=>JSON.stringify({format:'triAI.repositories',version:1,
    repositories:[{name:'app',url,branches:['main','dev','next']}]})}
  fireEvent.change(document.querySelector('input[type=file]')!,{target:{files:[file]}})
  await screen.findByText('新增 1 项，已跳过 2 项')
  fireEvent.click(screen.getByRole('button',{name:'添加并构建 1'}))
  await vi.waitFor(()=>expect(save).toHaveBeenCalledWith([{name:'应用',url,branches:['main','dev','next']}]))
})

test('keeps the pasted rows available for retry after a browser storage failure',async()=>{
  const save=vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true)
  const onAuthorized=vi.fn()
  const close=vi.fn()
  const props={rows:[],save,close,onAuthorized}
  const {rerender}=render(<BrowserAdd {...props}/>)
  const url='https://example.com/team/web.git'
  fireEvent.paste(screen.getByRole('table',{name:'仓库清单'}),{
    clipboardData:{getData:()=>url+'\tmain\n'+url+'\trelease/v1'}
  })
  const submit=()=>fireEvent.click(screen.getByRole('button',{name:/添加并构建/}))
  submit()
  await vi.waitFor(()=>expect(save).toHaveBeenCalledOnce())
  expect(onAuthorized).not.toHaveBeenCalled()
  rerender(<BrowserAdd {...props} saveError="清单未保存"/>)
  expect(screen.getByRole('alert').textContent).toContain('清单未保存')
  expect(close).not.toHaveBeenCalled()
  submit()
  const expected=[{name:'web',url,branches:['main','release/v1']}]
  expect(save.mock.calls).toEqual([[expected],[expected]])
  expect(fetch).toHaveBeenCalledOnce()
  expect(onAuthorized).toHaveBeenCalledWith([{name:'web',url,branch:'main'},{name:'web',url,branch:'release/v1'}])
})

test('one confirmation authorizes all scanned repositories before saving and indexing',async()=>{
  const items=['runtime','compiler'].map((name,i)=>({name,branch:i?'dev':'main',commit:String(i+1).repeat(40)}))
  const repositories=items.map(({name,branch,commit})=>({name,branches:[{name:branch,commit}]}))
  const request=vi.fn().mockResolvedValueOnce({ok:true,json:async()=>({result:repositories})})
    .mockResolvedValueOnce({ok:false,json:async()=>({error:'STALE'})})
    .mockResolvedValueOnce({ok:true,json:async()=>({result:true})})
  vi.stubGlobal('fetch',request)
  const save=vi.fn(),onAuthorized=vi.fn()
  render(<BrowserAdd rows={[]} save={save} onAuthorized={onAuthorized} close={()=>{}}/>)
  fireEvent.click(screen.getByText('扫描父目录'))
  const confirm=await screen.findByRole('button',{name:'授权并添加 2'})
  expect(request).toHaveBeenCalledTimes(1)
  fireEvent.click(confirm)
  await screen.findByRole('alert')
  expect(save).not.toHaveBeenCalled()
  expect(onAuthorized).not.toHaveBeenCalled()
  fireEvent.click(confirm)
  await vi.waitFor(()=>expect(save).toHaveBeenCalledTimes(1))
  expect(request).toHaveBeenCalledTimes(3)
  expect(request).toHaveBeenLastCalledWith('/__triai/authorize',expect.objectContaining({body:JSON.stringify({items})}))
  expect(onAuthorized).toHaveBeenCalledWith(items.map(({name,branch})=>({name,branch})))
})


test('a failed remote fetch neither saves a manifest nor starts indexing',async()=>{
  vi.stubGlobal('fetch',vi.fn().mockResolvedValue({ok:true,json:async()=>({error:'FETCH_FAILED'})}))
  const onAuthorized=vi.fn()
  const save=paste(url+'\tdev',onAuthorized)
  fireEvent.click(screen.getByRole('button',{name:/添加并构建/}))
  expect((await screen.findByRole('alert')).textContent).toContain('拉取失败')
  expect(save).not.toHaveBeenCalled()
  expect(onAuthorized).not.toHaveBeenCalled()
})

test('limits the first checkout and index request to the selected directories',async()=>{
  const onAuthorized=vi.fn()
  const repo='https://example.org/infra/large'
  const save=paste(repo+'\tmain',onAuthorized)
  fireEvent.click(screen.getByRole('button',{name:'索引目录'}))
  const input=screen.getByLabelText('目录列表')
  fireEvent.change(input,{target:{value:'../private'}})
  expect(screen.getByRole('button',{name:'确定'}).hasAttribute('disabled')).toBe(true)
  fireEvent.change(input,{target:{value:'llvm/\nlldb/'}})
  fireEvent.click(screen.getByRole('button',{name:'确定'}))
  fireEvent.click(await screen.findByRole('button',{name:'添加并构建 1'}))
  await vi.waitFor(()=>expect(onAuthorized).toHaveBeenCalledOnce())
  const item={name:'large',url:repo,branches:['main'],includeDirs:['llvm','lldb']}
  expect(save.mock.calls[0][0][1]).toEqual(item)
  expect(JSON.parse(vi.mocked(fetch).mock.calls[0][1]?.body as string).remotes).toEqual([item])
  expect(onAuthorized).toHaveBeenCalledWith([{name:'large',url:repo,branch:'main',includeDirs:item.includeDirs}])
})
