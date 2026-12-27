import {StrictMode} from 'react'
import {act,cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import type {SavedSetup,SetupPicker,SetupRepository} from '../../api/setup'
import {Setup} from './Setup'

afterEach(cleanup)
const first:SetupRepository={name:'应用',branches:[
  {name:'feature/新接口',commit:'a'.repeat(40)},{name:'main',commit:'b'.repeat(40)},
]}
const second:SetupRepository={name:'库',branches:[{name:'main',commit:'c'.repeat(64)}]}
const button=(name:string)=>screen.getByRole('button',{name})
const select=(name:string)=>screen.getByRole('combobox',{name})
function host(){
  return {pick:vi.fn<SetupPicker['pick']>(),clear:vi.fn<SetupPicker['clear']>().mockResolvedValue(undefined)}
}

const profile:SavedSetup={repositories:[
  {name:first.name,branch:'main',commit:first.branches[1].commit},
  {name:second.name,branch:'main',commit:second.branches[0].commit},
]}
function persistent(){
  return {...host(),saved:vi.fn<NonNullable<SetupPicker['saved']>>().mockResolvedValue(null),
    save:vi.fn<NonNullable<SetupPicker['save']>>()}
}

function builder(){
  return {...persistent(),build:vi.fn<NonNullable<SetupPicker['build']>>()}
}

function reader(){
  const picker={...persistent(),open:vi.fn<NonNullable<SetupPicker['open']>>()}
  picker.saved.mockResolvedValue(profile)
  return picker
}

test('a restored reader opens only on click and waits for the host to replace Setup',async()=>{
  const picker=reader()
  let finish!:()=>void
  picker.open.mockImplementationOnce(()=>new Promise<void>(resolve=>{finish=resolve}))
  const {container}=render(<StrictMode><Setup picker={picker}/></StrictMode>)
  expect(screen.queryByText('打开知识库')).toBeNull()
  const open=await screen.findByRole('button',{name:'打开知识库'})
  expect(screen.getAllByRole('button')).toEqual([open])
  expect(screen.queryByRole('combobox')).toBeNull()
  expect(open.querySelector('svg')).toBeTruthy()
  expect(screen.queryByText('构建索引')).toBeNull()
  expect(picker.open).not.toHaveBeenCalled()
  fireEvent.click(open)
  fireEvent.click(open)
  expect(picker.open.mock.calls).toEqual([[]])
  expect(container.querySelector('.setup-loader output')?.textContent).toBe('正在打开知识库…')
  expect(screen.queryByRole('button')).toBeNull()
  await act(async()=>finish())
  expect(screen.getByText('正在打开知识库…')).toBeTruthy()
  expect(screen.queryByRole('button')).toBeNull()
  expect(screen.queryByText('打开知识库')).toBeNull()
  expect(screen.queryByText('索引已生成')).toBeNull()
  expect(picker.pick).not.toHaveBeenCalled()
  expect(picker.save).not.toHaveBeenCalled()
  expect(picker.clear).not.toHaveBeenCalled()
})

test('an open failure stays retryable and never discloses host paths; stale requires a new read',async()=>{
  const picker=reader()
  picker.open.mockRejectedValueOnce(new Error('/host/path'))
    .mockRejectedValueOnce(new Error('STALE')).mockRejectedValueOnce(new Error('FORBIDDEN'))
  render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'打开知识库'}))
  await screen.findByText('知识库打开失败')
  expect(screen.queryByText(/host|构建索引|正在打开知识库/)).toBeNull()
  expect(screen.getByText(first.name)).toBeTruthy()
  expect(screen.getByText(second.name)).toBeTruthy()
  expect(screen.getAllByRole('button')).toEqual([button('打开知识库')])
  fireEvent.click(button('打开知识库'))
  await screen.findByText('仓库配置已变化')
  expect(screen.queryByText('打开知识库')).toBeNull()
  expect(screen.getAllByRole('button')).toEqual([button('重新读取')])
  fireEvent.click(button('重新读取'))
  fireEvent.click(await screen.findByRole('button',{name:'打开知识库'}))
  expect(picker.saved).toHaveBeenCalledTimes(2)
  await screen.findByText('仓库访问权限已失效')
  expect(screen.queryByText(first.name)).toBeNull()
  expect(screen.queryByRole('button')).toBeNull()
  expect(picker.clear).not.toHaveBeenCalled()
  expect(picker.pick).not.toHaveBeenCalled()
  expect(picker.save).not.toHaveBeenCalled()
})

test('a saved selection without a first build can still be cleared and selected again',async()=>{
  const picker={...builder(),requiresFreshSelection:true}
  picker.saved.mockResolvedValueOnce(profile)
  picker.pick.mockResolvedValueOnce(first)
  picker.save.mockResolvedValueOnce({repositories:[profile.repositories[0]]})
  render(<Setup picker={picker}/>)
  await screen.findByText('请重新选择仓库')
  expect(screen.getAllByRole('button')).toEqual([button('清空')])
  fireEvent.click(button('清空'))
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  fireEvent.change(select('主仓库分支'),{target:{value:'main'}})
  fireEvent.click(button('保存'))
  await screen.findByText('已保存')
  expect(screen.queryByText('打开知识库')).toBeNull()
  expect(button('构建索引')).toBeTruthy()
  expect(button('清空')).toBeTruthy()
  expect(picker.clear).toHaveBeenCalledOnce()
  expect(picker.build).not.toHaveBeenCalled()
})

test('conflicting capabilities and a late open response both fail closed',async()=>{
  const before=reader()
  const after={...builder(),open:vi.fn<NonNullable<SetupPicker['open']>>()}
  after.saved.mockResolvedValue(profile)
  let reject!:(error:Error)=>void
  before.open.mockImplementationOnce(()=>new Promise<void>((_,fail)=>{reject=fail}))
  const {rerender}=render(<Setup picker={before}/>)
  fireEvent.click(await screen.findByRole('button',{name:'打开知识库'}))
  rerender(<Setup picker={after}/>)
  await screen.findByText('已保存')
  await act(async()=>reject(new Error('FORBIDDEN')))
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.queryByText(/打开知识库|构建索引/)).toBeNull()
  expect(screen.queryByRole('button')).toBeNull()
  expect(after.clear).not.toHaveBeenCalled()
  expect(after.open).not.toHaveBeenCalled()
  expect(after.build).not.toHaveBeenCalled()
})

test('an explicit build uses the saved choices and renders the actual index receipt only after completion',async()=>{
  const picker=builder()
  picker.pick.mockResolvedValueOnce(first).mockResolvedValueOnce(second)
  picker.save.mockResolvedValueOnce(profile)
  let finish!:(result:{files:number;spans:number})=>void
  picker.build.mockImplementationOnce(()=>new Promise<{files:number;spans:number}>(resolve=>{finish=resolve}))
  const {container}=render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  fireEvent.change(select('主仓库分支'),{target:{value:'main'}})
  fireEvent.click(button('添加依赖'))
  await screen.findByText(second.name)
  expect(screen.queryByText('构建索引')).toBeNull()
  fireEvent.click(button('保存'))
  await screen.findByText('已保存')
  expect(picker.build).not.toHaveBeenCalled()
  const trigger=button('构建索引')
  fireEvent.click(trigger)
  fireEvent.click(trigger)
  expect(picker.build.mock.calls).toEqual([[]])
  expect(container.querySelector('.setup-loader output')?.textContent).toBe('正在构建索引…')
  expect(screen.queryByText('索引已生成')).toBeNull()
  expect((button('清空') as HTMLButtonElement).disabled).toBe(true)
  fireEvent.click(button('清空'))
  expect(picker.clear).not.toHaveBeenCalled()
  await act(async()=>finish({files:2,spans:19}))
  expect(container.querySelector('.setup-loader')).toBeNull()
  expect(screen.getByText('索引已生成')).toBeTruthy()
  expect(screen.getByText('2 个文件')).toBeTruthy()
  expect(screen.getByText('19 个片段')).toBeTruthy()
  expect(screen.getByText('已保存')).toBeTruthy()
  expect(screen.getByText(first.name)).toBeTruthy()
  expect(screen.getByText(second.name)).toBeTruthy()
  expect(screen.queryByText('构建索引')).toBeNull()
  fireEvent.click(button('清空'))
  await screen.findByText('添加仓库')
  expect(screen.queryByText('索引已生成')).toBeNull()
})

test('restoring the saved profile never builds implicitly, failed and malformed responses allow retry',async()=>{
  const picker=builder()
  picker.saved.mockResolvedValue(profile)
  picker.build.mockRejectedValueOnce(new Error('/private/secret'))
    .mockResolvedValueOnce({files:-1,spans:7})
    .mockResolvedValueOnce({files:2,spans:Number.MAX_SAFE_INTEGER+1})
    .mockResolvedValueOnce({files:0,spans:0})
  render(<Setup picker={picker}/>)
  await screen.findByText('已保存')
  expect(picker.build).not.toHaveBeenCalled()
  for(let i=0;i<3;i++){
    fireEvent.click(button('构建索引'))
    await screen.findByText('索引构建失败')
    expect(screen.queryByText(/索引已生成|secret|个文件/)).toBeNull()
    expect(screen.getByText(second.name)).toBeTruthy()
    expect(button('清空')).toBeTruthy()
  }
  fireEvent.click(button('构建索引'))
  await screen.findByText('0 个文件')
  expect(screen.getByText('0 个片段')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  expect(picker.build).toHaveBeenCalledTimes(4)
})

test('a stale build requires fresh metadata before retry; revocation hides the profile',async()=>{
  const picker=builder()
  picker.saved.mockResolvedValue(profile)
  picker.build.mockRejectedValueOnce(new Error('STALE')).mockRejectedValueOnce(new Error('FORBIDDEN'))
  render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'构建索引'}))
  await screen.findByText('仓库配置已变化')
  expect(screen.queryByText('构建索引')).toBeNull()
  expect(button('清空')).toBeTruthy()
  fireEvent.click(button('重新读取'))
  fireEvent.click(await screen.findByRole('button',{name:'构建索引'}))
  expect(picker.saved).toHaveBeenCalledTimes(2)
  await screen.findByText('仓库访问权限已失效')
  expect(screen.queryByText(first.name)).toBeNull()
  expect(screen.queryByText('索引已生成')).toBeNull()
})

test('a late build receipt cannot appear in a new picker session',async()=>{
  const before=builder(),after=builder()
  before.saved.mockResolvedValue(profile)
  let finish!:(result:{files:number;spans:number})=>void
  before.build.mockImplementationOnce(()=>new Promise<{files:number;spans:number}>(resolve=>{finish=resolve}))
  const {rerender}=render(<Setup picker={before}/>)
  fireEvent.click(await screen.findByRole('button',{name:'构建索引'}))
  rerender(<Setup picker={after}/>)
  await screen.findByText('添加仓库')
  await act(async()=>finish({files:2,spans:3}))
  expect(screen.queryByText('索引已生成')).toBeNull()
  expect(screen.queryByText('构建索引')).toBeNull()
})

test('save uses only ordered branch pins; confirmation locks choices and never overwrites',async()=>{
  const picker=persistent()
  picker.pick.mockResolvedValueOnce(first).mockResolvedValueOnce(second)
  let finish!:(receipt:SavedSetup)=>void
  picker.save.mockImplementationOnce(()=>new Promise<SavedSetup>(resolve=>{finish=resolve}))
  render(<StrictMode><Setup picker={picker}/></StrictMode>)
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  expect(picker.saved).toHaveBeenCalledOnce()
  fireEvent.change(select('主仓库分支'),{target:{value:'main'}})
  fireEvent.click(button('添加依赖'))
  await screen.findByText(second.name)
  expect(picker.save).not.toHaveBeenCalled()
  fireEvent.click(button('保存'))
  expect(picker.save.mock.calls).toEqual([[[
    {branch:'main',commit:first.branches[1].commit},
    {branch:'main',commit:second.branches[0].commit},
  ]]])
  expect(screen.queryByText(/^(已保存|配置已保存|上次保存的配置)$/)).toBeNull()
  expect((button('清空') as HTMLButtonElement).disabled).toBe(true)
  await act(async()=>finish(profile))
  expect(screen.getByRole('status').textContent).toBe('配置已保存')
  expect(screen.queryByRole('combobox')).toBeNull()
  expect(screen.getAllByRole('button')).toEqual([button('清空')])
  for(const [i,role] of ['主仓库','依赖仓库'].entries()){
    const row=within(screen.getByRole('group',{name:role}))
    const pin=profile.repositories[i]
    expect(row.getByText(pin.name)).toBeTruthy()
    expect(row.getByText(pin.branch)).toBeTruthy()
    expect(row.getByText(pin.commit)).toBeTruthy()
  }
})

test('restore reads only summaries and clears only on explicit confirmation from the host',async()=>{
  const picker=persistent()
  picker.saved.mockResolvedValueOnce(profile)
  let finish!:()=>void
  picker.clear.mockImplementationOnce(()=>new Promise<void>(resolve=>{finish=resolve}))
  render(<Setup picker={picker}/>)
  expect(screen.queryByText('添加仓库')).toBeNull()
  await screen.findByText('上次保存的配置')
  expect(picker.pick).not.toHaveBeenCalled()
  expect(picker.save).not.toHaveBeenCalled()
  expect(picker.clear).not.toHaveBeenCalled()
  fireEvent.click(button('清空'))
  expect(screen.getByText(second.branches[0].commit)).toBeTruthy()
  await act(async()=>finish())
  expect(screen.queryByText(/^(已保存|配置已保存|上次保存的配置)$/)).toBeNull()
  expect(screen.queryByText(first.name)).toBeNull()
  expect(button('添加仓库')).toBeTruthy()
})

test('failed metadata read never offers to replace or clear an unknown profile',async()=>{
  const picker=persistent()
  picker.saved.mockRejectedValueOnce(new Error('/secret')).mockResolvedValueOnce(profile)
  render(<Setup picker={picker}/>)
  await screen.findByText('无法读取已保存的仓库')
  expect(screen.queryByText(/secret|添加仓库|清空/)).toBeNull()
  fireEvent.click(button('重新读取'))
  await screen.findByText('上次保存的配置')
  expect(picker.clear).not.toHaveBeenCalled()
})

test.each(['STALE','mismatch'])('save %s requires a fresh receipt instead of reporting success',async kind=>{
  const picker=persistent()
  picker.pick.mockResolvedValueOnce(first)
  if(kind==='STALE')picker.save.mockRejectedValueOnce(new Error('STALE'))
  else picker.save.mockResolvedValueOnce({repositories:[profile.repositories[0]]})
  render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  fireEvent.click(button('保存'))
  await screen.findByRole('alert')
  expect(screen.queryByText(/^(已保存|配置已保存|上次保存的配置)$/)).toBeNull()
  expect(screen.queryByText('清空')).toBeNull()
  picker.saved.mockResolvedValueOnce(profile)
  fireEvent.click(button('重新读取'))
  await screen.findByText('上次保存的配置')
  expect(screen.getByText(second.name)).toBeTruthy()
  expect(picker.save).toHaveBeenCalledOnce()
})

test('a conflicting draft cannot be replaced by repeatedly reading the saved profile',async()=>{
  const picker=persistent()
  picker.pick.mockResolvedValueOnce(first)
  picker.save.mockRejectedValueOnce(new Error('STALE'))
  render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  fireEvent.click(button('保存'))
  await screen.findByText('仓库配置已变化')
  picker.saved.mockRejectedValueOnce(new Error('STALE'))
  fireEvent.click(button('重新读取'))
  await screen.findByText('配置已变更，请重新打开窗口')
  expect(screen.queryByRole('button')).toBeNull()
  expect(screen.queryByText(/^(已保存|配置已保存|上次保存的配置)$/)).toBeNull()
  expect(picker.saved).toHaveBeenCalledTimes(2)
  expect(picker.clear).not.toHaveBeenCalled()
})

test('a moved ref requires a new selection and a partial bridge never offers save',async()=>{
  const picker=persistent()
  picker.pick.mockResolvedValue(first)
  picker.save.mockRejectedValueOnce(new Error('BAD_REPOSITORY'))
  const {rerender}=render(<Setup picker={picker}/>)
  fireEvent.click(await screen.findByRole('button',{name:'添加仓库'}))
  await screen.findByText(first.name)
  fireEvent.click(button('保存'))
  await screen.findByText('仓库或分支已变化，清空后重选')
  expect(screen.getAllByRole('button')).toEqual([button('清空')])
  rerender(<Setup picker={{...picker,saved:undefined}}/>)
  fireEvent.click(button('添加仓库'))
  await screen.findByText(first.name)
  expect(screen.queryByText('保存')).toBeNull()
})

test('two explicit picks preserve independent branch choices and display only the supplied commits',async()=>{
  const picker=host()
  picker.pick.mockResolvedValueOnce(first).mockResolvedValueOnce(second)
  render(<Setup picker={picker}/>)
  expect(picker.pick).not.toHaveBeenCalled()
  expect(picker.clear).not.toHaveBeenCalled()
  fireEvent.click(button('添加仓库'))
  expect(picker.pick.mock.calls).toEqual([[]])
  await screen.findByText(first.name)
  expect(screen.getByText(first.branches[0].commit)).toBeTruthy()
  fireEvent.change(select('主仓库分支'),{target:{value:'main'}})
  expect(screen.queryByText(first.branches[0].commit)).toBeNull()
  fireEvent.click(button('添加依赖'))
  await screen.findByText(second.name)
  expect(picker.pick.mock.calls).toEqual([[],[]])
  expect((select('主仓库分支') as HTMLSelectElement).value).toBe('main')
  expect((select('依赖仓库分支') as HTMLSelectElement).value).toBe('main')
  expect(screen.getByText(first.branches[1].commit)).toBeTruthy()
  expect(screen.getByText(second.branches[0].commit)).toBeTruthy()
  expect(screen.getAllByRole('button')).toEqual([button('清空')])
  fireEvent.click(button('清空'))
  expect(picker.clear.mock.calls).toEqual([[]])
  await screen.findByText('添加仓库')
  expect(screen.queryAllByRole('combobox')).toHaveLength(0)
  expect(screen.queryByText(second.name)).toBeNull()
})

test('pending dialogs are exclusive; cancelling or rejecting a duplicate keeps the root',async()=>{
  const picker=host()
  let finish!:(repo:null)=>void
  picker.pick.mockResolvedValueOnce(first)
    .mockImplementationOnce(()=>new Promise<null>(resolve=>{finish=resolve}))
    .mockRejectedValueOnce(new Error('DUPLICATE'))
  render(<Setup picker={picker}/>)
  fireEvent.click(button('添加仓库'))
  await screen.findByText(first.name)
  fireEvent.click(button('添加依赖'))
  fireEvent.click(button('添加依赖'))
  fireEvent.click(button('清空'))
  expect(picker.pick).toHaveBeenCalledTimes(2)
  expect(picker.clear).not.toHaveBeenCalled()
  expect((select('主仓库分支') as HTMLSelectElement).disabled).toBe(true)
  await act(async()=>finish(null))
  expect(screen.queryByRole('alert')).toBeNull()
  fireEvent.click(button('添加依赖'))
  await screen.findByText('仓库已添加')
  expect(screen.getByText(first.name)).toBeTruthy()
  expect(screen.getAllByRole('combobox')).toHaveLength(1)
  expect(button('添加依赖')).toBeTruthy()
})

test('a failed clear preserves the selection until confirmed and never renders bridge errors',async()=>{
  const picker=host()
  picker.pick.mockResolvedValueOnce(first)
  picker.clear.mockRejectedValueOnce(new Error('/private/secret'))
  render(<Setup picker={picker}/>)
  fireEvent.click(button('添加仓库'))
  await screen.findByText(first.name)
  fireEvent.click(button('清空'))
  await screen.findByText('清空失败')
  expect(screen.getByText(first.name)).toBeTruthy()
  expect(screen.queryByText(/secret|添加依赖/)).toBeNull()
  fireEvent.click(button('清空'))
  await screen.findByText('添加仓库')
  expect(screen.queryByRole('alert')).toBeNull()
})

test('a revoked picker removes the previous names, commits and controls',async()=>{
  const picker=host()
  picker.pick.mockResolvedValueOnce(first).mockRejectedValueOnce(new Error('FORBIDDEN'))
  render(<Setup picker={picker}/>)
  fireEvent.click(button('添加仓库'))
  await screen.findByText(first.name)
  fireEvent.click(button('添加依赖'))
  await screen.findByText('仓库访问权限已失效')
  expect(screen.queryByText(first.name)).toBeNull()
  expect(screen.queryByText(first.branches[0].commit)).toBeNull()
  expect(screen.queryByRole('button')).toBeNull()
})

test('a replacement picker never receives a late repository from the previous session',async()=>{
  const before=host(),after=host()
  let finish!:(repo:SetupRepository)=>void
  before.pick.mockImplementationOnce(()=>new Promise<SetupRepository>(resolve=>{finish=resolve}))
  after.pick.mockResolvedValueOnce(second)
  const {rerender}=render(<Setup picker={before}/>)
  fireEvent.click(button('添加仓库'))
  rerender(<Setup picker={after}/>)
  fireEvent.click(button('添加仓库'))
  await screen.findByText(second.name)
  await act(async()=>finish(first))
  expect(screen.queryByText(first.name)).toBeNull()
  expect(screen.getByText(second.name)).toBeTruthy()
  expect(before.clear).not.toHaveBeenCalled()
})
