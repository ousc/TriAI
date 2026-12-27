import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {createService,type Frame} from '../../api/contracts'
import {protocol} from '../../api/generated'
import {localReply} from '../../api/local'
import {DecisionForm,type DecisionHost,type Target} from './DecisionForm'
import {DecisionHistory,type Citation,type HistoryEntry} from './DecisionHistory'
import {ReviewPage,type ReviewHost} from './ReviewPage'

afterEach(cleanup)
const context={workspace:'w',release:'review-2'}
const target:Target={...context,revision:'frozen',snapshot:'1',fragment:'2',claim:'3',item:'4',task:'5'}

test.each(['FORBIDDEN','UNAUTHORIZED','STALE_PARENT'] as const)(
  '%s at commit preserves the draft and requires a new check and explicit click',async error=>{
    let revision=target.revision
    const sequence:string[]=[]
    const submit=vi.fn<DecisionHost['submit']>(async request=>{
      sequence.push('submit')
      const frame={id:'review',op:'review_decide' as const,
        args:{...context,revision:request.revision,decision:'staged-confirmation'}}
      const receipt=localReply(frame,sequence.filter(s=>s==='submit').length===1?
        {id:frame.id,error}:{id:frame.id,result:{job_id:'rebuild'}})
      expect(receipt.job_id).toBe('rebuild')
      return {workspace:'w',parent:request.release,release:'review-3',decision:'accepted-4'}
    })
    const host:ReviewHost={
      locate:vi.fn(),
      read:async pin=>({...pin,revision:'frozen',groups:[{
        snapshot:'1',fragment:'2',claim:'3',title:'查询契约',original:'上次成功发布',
        applicable:true,r69:false,candidates:[{id:'4',task:'5',proposal:'保留旧结果',status:'pending',
          allowed:['confirm'],r68:false,history:[]}],
      }]}),
      decisions:{submit,async check(request){
        sequence.push('check')
        const frame={id:'queue',op:'review_queue' as const,args:context}
        const page=localReply(frame,{id:frame.id,result:{release:request.release,candidates:['4'],next_cursor:null}})
        return {...request,revision,allowed:page.candidates.includes(request.item)?['confirm']:[]}
      }},
    }
    render(<ReviewPage context={context} host={host} selection="4"/>)
    const reason=await screen.findByLabelText('审核理由')
    fireEvent.change(reason,{target:{value:'  与原始约定一致  '}})
    const button=screen.getByRole('button',{name:'确认'})
    fireEvent.click(button)
    fireEvent.click(button)
    await screen.findByText(error==='STALE_PARENT'?/版本冲突/:/无权提交/)
    expect(screen.getByDisplayValue(/与原始约定一致/)).toBeTruthy()
    expect(button.hasAttribute('disabled')).toBe(true)
    expect(submit).toHaveBeenCalledTimes(1)
    const retry=screen.getByRole('button',{name:'复核版本与权限'})
    revision='other-revision'
    fireEvent.click(retry)
    await screen.findByText(/候选版本已变更/)
    expect(button.hasAttribute('disabled')).toBe(true)
    revision='frozen'
    fireEvent.click(retry)
    await screen.findByText(/版本与权限已复核/)
    expect(button.hasAttribute('disabled')).toBe(false)
    expect(submit).toHaveBeenCalledTimes(1)
    fireEvent.click(button)
    await screen.findByText(/已记录决定 accepted-4/)
    expect(sequence).toEqual(['check','submit','check','check','check','submit'])
    expect(submit.mock.calls[1][0]).toEqual({...target,action:'confirm',reason:'与原始约定一致'})
    expect(screen.getByText(/待审 · 4/)).toBeTruthy()
    expect(screen.queryByText(/已确认 · 4/)).toBeNull()
  })

const citation:Citation={workspace:'w',release:'review-1',revision:'design.md@1',fragment:'6',
  quote:'按旧版本读取',honey_id:'original',r80:['1','2','3','4','5','6','7']}
const initial:HistoryEntry={sequence:'1',event:'proposal',decision:'提议',reason:'读写分离',
  discarded:[],counter:[],conflict:false,citations:[]}
const entries:HistoryEntry[]=[
  {...initial,sequence:'11',event:'reconsideration',decision:'复议二',reason:'前提不再成立',invalidAssumption:'读写同版'},
  {...initial,sequence:'10',event:'replacement',decision:'决定二',reason:'新清单已发布',
    conflict:true,discarded:['强制重启'],counter:['读者仍持有旧租约']},
  initial,
  {...initial,sequence:'2',event:'review',decision:'决定一',reason:'旧清单仍可读取',
    citations:[citation,{...citation,workspace:'other',quote:'其他工作区'}]},
]
function summary(frame:Frame,overrides:Record<string,unknown>={}){
  return {id:frame.id,result:{workspace:'w',release:'review-1',rule_version:'triai/1',
    result:{view:'summary',member:true,honey_id:'original',relation:'R80',args:citation.r80,...overrides}}}
}
test('historical R80 lookup rejects a mismatched reason, missing support and revoked access before recovery',async()=>{
  const calls:Frame[]=[]
  const service=createService({protocol,async send(frame){
    calls.push(frame)
    switch(calls.length){
      case 1:return summary(frame,{args:['1','2','3','4','9','6','7']})
      case 2:return summary(frame,{member:false})
      case 3:return {id:frame.id,error:'FORBIDDEN'}
      default:return summary(frame)
    }
  }})
  const locate=vi.fn()
  render(<DecisionHistory context={context} entries={entries} service={service} locate={locate}/>)
  fireEvent.click(screen.getByText(/决定历史/))
  expect(screen.getAllByRole('listitem').map(item=>item.querySelector('strong')?.textContent)).toEqual([
    '修订 1 · 提议','修订 2 · 审核 · 决定一','修订 10 · 替代 · 决定二','修订 11 · 复议 · 复议二',
  ])
  expect(screen.getByText('争议理由').nextElementSibling?.textContent).toBe('新清单已发布')
  expect(screen.getByText('强制重启')).toBeTruthy()
  expect(screen.getByText('读者仍持有旧租约')).toBeTruthy()
  expect(screen.getByText(/待复议 · 假设失效 · 读写同版/)).toBeTruthy()
  expect(screen.queryByText(/其他工作区/)).toBeNull()
  const open=screen.getByRole('button',{name:/查看引文/})
  for(let attempt=1;attempt<=3;attempt++){
    fireEvent.click(open)
    await screen.findByRole('alert')
    expect(calls).toHaveLength(attempt)
    expect(locate).not.toHaveBeenCalled()
  }
  fireEvent.click(open)
  await waitFor(()=>expect(locate).toHaveBeenCalledWith(citation))
  expect(screen.queryByRole('alert')).toBeNull()
  for(const request of calls){
    expect(request.op).toBe('explain')
    expect(request.args).toEqual({workspace:'w',release:'review-1',view:'summary',subject:{honey_id:'original'}})
  }
})

test('leaving a history entry cancels the old citation request, even if the transport replies later',async()=>{
  let finish!:()=>void
  let signal:AbortSignal|undefined
  const service=createService({protocol,send(frame,abort){
    signal=abort
    return new Promise(resolve=>{finish=()=>resolve(summary(frame))})
  }})
  const locate=vi.fn()
  const view=render(<DecisionHistory context={context} entries={entries} service={service} locate={locate}/>)
  fireEvent.click(screen.getByText(/决定历史/))
  fireEvent.click(screen.getByRole('button',{name:/查看引文/}))
  view.rerender(<DecisionHistory context={{...context,release:'review-3'}} entries={[]} service={service} locate={locate}/>)
  expect(signal?.aborted).toBe(true)
  await act(async()=>finish())
  expect(locate).not.toHaveBeenCalled()
  expect(screen.getByText('暂无决定')).toBeTruthy()
})

test.each(['check','submit'] as const)('revocation during %s suppresses stale results and removes the draft',async phase=>{
  let finish!:()=>void
  const pending=new Promise<void>(resolve=>{finish=resolve})
  let signal!:AbortSignal
  const host:DecisionHost={
    async check(request,s){
      signal=s
      if(phase==='check') await pending
      return {...request,allowed:['confirm']}
    },
    submit:vi.fn(async()=>{
      await pending
      return {workspace:'w',parent:context.release,release:'next',decision:'stale'}
    }),
  }
  const props={host,target,original:'原文',proposal:'修改'}
  const view=render(<DecisionForm {...props} allowed={['confirm']}/>)
  fireEvent.change(screen.getByLabelText('审核理由'),{target:{value:'旧草稿'}})
  fireEvent.click(screen.getByRole('button',{name:'确认'}))
  if(phase==='submit') await waitFor(()=>expect(host.submit).toHaveBeenCalledTimes(1))
  view.rerender(<DecisionForm {...props} allowed={[]}/>)
  expect(signal.aborted).toBe(true)
  expect(screen.queryByLabelText('审核理由')).toBeNull()
  await act(async()=>{finish();await pending})
  expect(host.submit).toHaveBeenCalledTimes(phase==='check'?0:1)
  expect(screen.queryByText(/已记录决定/)).toBeNull()
  view.rerender(<DecisionForm {...props} allowed={['confirm']}/>)
  expect(screen.queryByDisplayValue('旧草稿')).toBeNull()
  expect(screen.getByRole('button',{name:'确认'}).hasAttribute('disabled')).toBe(true)
})
