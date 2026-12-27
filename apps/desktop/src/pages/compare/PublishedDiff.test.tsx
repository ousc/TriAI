import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {createService,type Context,type Frame} from '../../api/contracts'
import {protocol} from '../../api/generated'
import {PublishedRelations} from '../PublishedRelations'

afterEach(cleanup)
const scope={workspace:'w',release:'r'}
const context:Context={...scope,targets:[],snapshots:['21','22'],changes:['9'],rule_version:'triai/1'}
function mount(page:'compare'|'review') {
  const calls:Frame[]=[]
  const rows:Record<string,string[][]>={
    R48:[['9','21','22']],
    R51:[['9','30','0'],['9','31','1'],['9','32','2'],['9','33','1']],
    R54:[['9','32','71']],
    R64:[['9','81','32']],
    R68:[['22','91','32']],
  }
  const service=createService({protocol,async send(frame) {
    calls.push(frame)
    if(frame.op!=='query'||frame.args.request.op!=='select') return {id:frame.id,error:'BAD_QUERY'}
    return {id:frame.id,result:{...scope,result:{
      op:'select',rows:rows[frame.args.request.relation],next_cursor:null,
    }}}
  }})
  render(<PublishedRelations context={context} page={page} selection="9" service={service}/>)
  return calls
}
async function line(text:string,type:string) {
  expect((await screen.findAllByText(text)).every(el=>el.closest('[data-diff]')?.getAttribute('data-diff')===type)).toBe(true)
}
test('only published claim changes count towards the diff, preserving scoped honey access',async()=>{
  const calls=mount('compare')
  await line('21','before')
  expect(document.querySelector('.tri-scene')).toBeNull()
  await line('22','after')
  expect(screen.queryByRole('group',{name:'已加载的主张变化'})).toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'主张变化'}))
  await line('撤回','remove')
  await line('新增','add')
  await line('依据改变','change')
  expect(screen.getByRole('group',{name:'已加载的主张变化'}).textContent).toContain('新增 2 · 撤回 1 · 依据改变 1')
  expect(screen.getAllByRole('button',{name:'查看蜜'})).toHaveLength(4)
  fireEvent.click(screen.getByRole('button',{name:'差异来源'}))
  await line('71','evidence')
  expect(screen.queryByRole('group',{name:'已加载的主张变化'})).toBeNull()
  expect(calls.map(frame=>frame.args)).toMatchObject(['R48','R51','R54'].map(relation=>({
    ...scope,request:{op:'select',relation,args:['9',null,null]},
  })))
})

test('loading, retry and empty comparison show distinct states',async()=>{
  let busy=true
  const service=createService({protocol,async send(frame) {
    if(busy) return {id:frame.id,error:'BUSY'}
    return {id:frame.id,result:{...scope,result:{op:'select',rows:[],next_cursor:null}}}
  }})
  const {container}=render(<PublishedRelations context={context} page="compare" selection="9" service={service}/>)
  expect(screen.getByText('正在读取…').closest('output')?.getAttribute('aria-live')).toBe('polite')
  expect(screen.getByRole('button',{name:'取消读取'})).toBeDefined()
  expect(container.querySelector('.tri-scene')).toBeNull()
  await screen.findByRole('alert')
  expect(container.querySelector('.tri-scene')).toBeNull()
  busy=false
  fireEvent.click(screen.getByRole('button',{name:'重试'}))
  await screen.findByText('暂无比较清单')
  expect(container.querySelector('.tri-scene-sync[data-motion="static"] .tri-scene-image[aria-hidden="true"]')).not.toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'差异来源'}))
  await screen.findByText('暂无差异来源')
  expect(container.querySelector('.tri-scene-honey[data-motion="static"]')).not.toBeNull()
  expect(container.querySelectorAll('.tri-scene')).toHaveLength(1)
  expect(screen.queryByRole('button',{name:'查看蜜'})).toBeNull()
})
test('read-only review never offers decisions or filters a snapshot as a change',async()=>{
  const calls=mount('review')
  await line('81','review')
  expect(screen.queryByRole('group',{name:'审核操作'})).toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'已否决提议'}))
  await line('91','rejected')
  expect(screen.queryByRole('group',{name:'审核操作'})).toBeNull()
  expect(calls.at(-1)?.args).toMatchObject({...scope,request:{relation:'R68',args:[null,null,null]}})
})
