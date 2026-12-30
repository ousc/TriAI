import {act,cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,expect,test} from 'vitest'
import {createService,type Release} from '../../api/contracts'
import {protocol} from '../../api/generated'
import {localReply} from '../../api/local'
import {navigate,parseRoute,useRoute} from '../../navigation/routes'
import {ReleasePicker,type HistoryHost} from '../versions/ReleasePicker'
import {ReviewPage,type Candidate,type ReviewHost} from './ReviewPage'

afterEach(()=>{cleanup();history.replaceState(null,'','/')})

const input={workspace:'w',release:'input'}
const scope={snapshot:'1',fragment:'2',claim:'3'}
const members=['101','102']
const revisions = new Map<string,{pending:string[];certificate:boolean;r68:string[];r69:boolean}>([
  ['input',    {pending:['101','102'],certificate:false,r68:[],r69:false}],
  ['partial',  {pending:['102'],certificate:false,r68:['101'],r69:false}],
  ['certified',{pending:['102'],certificate:true,r68:['101'],r69:false}],
  ['settled',  {pending:[],certificate:true,r68:['101','102'],r69:true}],
])

// In-memory transport only. Run the actual frame validators, React form,
// pinned reads and release picker at the protocol boundary.
function fixture() {
  const issued=['input']
  const asked:string[]=[]
  const decisions=new Map<string,{release:string;reason:string;decision:string}>()
  const jobs=new Map<string,()=>void>()
  let notify:((release:string)=>void)|undefined
  let queueFault:'missing'|'foreign'|undefined
  const publish=(release:string)=>{
    issued.unshift(release)
    notify?.(release)
  }
  const historyHost:HistoryHost={
    subscribe(_,listener){notify=listener;return ()=>{notify=undefined}},
    async history(args){
      const frame={id:'history',op:'history' as const,args}
      const page=localReply(frame,{id:frame.id,result:{releases:[...issued],next_cursor:null}})
      return {...page,workspace:args.workspace,details:new Map(page.releases.map(id=>
        [id,{commit:'unchanged',profile:'debug',dependencies:[]}]))}
    },
  }
  const ids=members.map(proposal=>{
    const frame={id:'propose-'+proposal,op:'propose' as const,args:{...input,proposal}}
    return localReply(frame,{id:frame.id,result:{proposal_id:proposal}}).proposal_id
  })
  function queue(pin:Release){
    const frame={id:'queue-'+pin.release,op:'review_queue' as const,args:pin}
    const page={candidates:revisions.get(pin.release)!.pending,next_cursor:null}
    return localReply(frame,{id:frame.id,result:queueFault==='missing'?page:
      {...page,release:queueFault==='foreign'?'other':pin.release}})
  }
  const service=createService({protocol,async send(frame){
    if(frame.op!=='query')throw Error('expected query')
    const {workspace,release,request}=frame.args
    if(request.op!=='ask')throw Error('expected ask')
    const revision=revisions.get(release)!
    const atom=request.query
    const key=atom.join('/')
    asked.push(release+'/'+key)
    const answers=new Map<string,boolean>([
      ['atom/R68/1/101/3',revision.r68.includes('101')],
      ['atom/R68/1/102/3',revision.r68.includes('102')],
      ['atom/R69/1/2/3',revision.r69],
    ])
    return {id:frame.id,result:{workspace,release,result:{op:'ask',member:answers.get(key)}}}
  }})
  const host:ReviewHost={
    locate(){},
    async read(pin,signal){
      const pending=queue(pin).candidates
      const ask=async(relation:string,term:string)=>{
        const answer=await service.call('query',{...pin,request:{
          op:'ask',query:['atom',relation,scope.snapshot,term,scope.claim],
        }},signal)
        if(answer.result.op!=='ask') throw Error('unexpected reply')
        return answer.result.member
      }
      const candidates=await Promise.all(ids.map(async(id):Promise<Candidate>=>{
        const r68=await ask('R68',id)
        const record=decisions.get(id)
        return {id,task:'8',proposal:'方案'+id,r68,status:r68?'rejected':'pending',
          allowed:pending.includes(id)?['reject']:[],history:r68&&record?[{
            sequence:id,event:'review',decision:record.decision,reason:record.reason,
            discarded:[],counter:[],conflict:false,citations:[],
          }]:[]}
      }))
      const certificate=revisions.get(pin.release)!.certificate?{...scope,id:'signed',members}:undefined
      return {...pin,revision:'doc/1',groups:[{...scope,title:'请求调度',original:'调用约定',
        applicable:true,candidates,certificate,r69:await ask('R69',scope.fragment)}]}
    },
    decisions:{
      async check(target){
        const pending=queue({workspace:target.workspace,release:target.release}).candidates
        return {...target,allowed:pending.includes(target.item)?['reject']:[]}
      },
      async submit(target){
        if(target.action!=='reject')throw Error('unexpected action')
        const decision='decision-'+target.item
        const frame={id:decision,op:'review_decide' as const,args:{
          workspace:target.workspace,release:target.release,revision:target.revision,decision,
        }}
        const {job_id}=localReply(frame,{id:frame.id,result:{job_id:'job-'+target.item}})
        // A job ID is not a published release. The host separately confirms
        // the parent chain and recorded decision when the rebuild completes.
        return new Promise<Release & {parent:string;decision:string}>(resolve=>jobs.set(job_id,()=>{
          const release=target.item==='101'?'partial':'settled'
          decisions.set(target.item,{release,decision,reason:target.reason})
          publish(release)
          resolve({workspace:target.workspace,parent:target.release,release,decision})
        }))
      },
    },
  }
  function Page(){
    const route=useRoute()
    if(!route?.context)throw Error('missing release')
    return <>
      <ReleasePicker route={{...route,context:route.context}} host={historyHost}/>
      <ReviewPage context={route.context} host={host} selection={route.selection}/>
    </>
  }
  navigate({page:'review',context:input,selection:'101'})
  return {Page,jobs,asked,publish,decisions,fault(value:typeof queueFault){queueFault=value}}
}

test('a queued denial stays pending until publication and historical releases retain their own R68 and R69',async()=>{
  const {Page,jobs,asked,publish,decisions}=fixture()
  render(<Page/>)
  async function reject(item:string,reason:string){
    const summary=await screen.findByText(new RegExp('待审 · '+item))
    const details=summary.closest<HTMLElement>('[data-disclosure]')!
    if(summary.getAttribute('aria-expanded')!=='true')fireEvent.click(summary)
    const form=within(details)
    fireEvent.change(form.getByLabelText('审核理由'),{target:{value:reason}})
    fireEvent.click(form.getByRole('button',{name:'否决'}))
    await waitFor(()=>expect(jobs.has('job-'+item)).toBe(true))
    expect(decisions.has(item)).toBe(false)
    expect(screen.queryByText(/已记录决定/)).toBeNull()
    expect(screen.queryByText('切换至新发布')).toBeNull()
    await act(async()=>{jobs.get('job-'+item)!()})
    await screen.findByText(new RegExp('已记录决定 decision-'+item))
    expect(summary.textContent).toContain('待审')
    fireEvent.click(await screen.findByText('切换至新发布'))
  }
  await reject('101','缺少适用条件')
  await screen.findByText(/已否决 · 101 .*R68/)
  expect(screen.getByText(/待审 · 102/)).toBeTruthy()
  expect(screen.getByText(/完整性证书缺失/)).toBeTruthy()
  expect(screen.queryByText(/已排除全部候选/)).toBeNull()
  act(()=>publish('certified'))
  fireEvent.click(await screen.findByText('切换至新发布'))
  await screen.findByText('完整性证书 signed')
  expect(screen.queryByText(/已排除全部候选/)).toBeNull()
  await reject('102','与原始约定冲突')
  await screen.findByText(/已排除全部候选 · R69/)
  expect(screen.getAllByText(/已否决 .*R68/)).toHaveLength(2)
  expect(screen.getByText('与原始约定冲突')).toBeTruthy()
  expect(decisions.get('102')?.release).toBe('settled')
  fireEvent.click(screen.getByText('发布历史 · settled'))
  fireEvent.click(await screen.findByText('切换到 partial'))
  await screen.findByText(/发布 partial · 审核清单/)
  expect(parseRoute(location.hash)?.context?.release).toBe('partial')
  expect(screen.getByText(/已否决 · 101 .*R68/)).toBeTruthy()
  expect(screen.getByText(/待审 · 102/)).toBeTruthy()
  expect(screen.getByText('缺少适用条件')).toBeTruthy()
  expect(screen.queryByText('与原始约定冲突')).toBeNull()
  expect(screen.queryByText(/已排除全部候选/)).toBeNull()
  expect(asked.slice(-3)).toEqual(['partial/atom/R68/1/101/3','partial/atom/R68/1/102/3','partial/atom/R69/1/2/3'])
})

test.each(['missing','foreign'] as const)('a %s review_queue release blocks both reads and submission',async fault=>{
  const f=fixture()
  f.fault(fault)
  render(<f.Page/>)
  await screen.findByText('清单加载失败')
  expect(f.asked).toEqual([])
  f.fault(undefined)
  fireEvent.click(screen.getByRole('button',{name:'重试'}))
  const trigger=await screen.findByText(/待审 · 101/)
  if(trigger.getAttribute('aria-expanded')!=='true')fireEvent.click(trigger)
  const form=within(trigger.closest<HTMLElement>('[data-disclosure]')!)
  fireEvent.change(form.getByLabelText('审核理由'),{target:{value:'保留草稿'}})
  f.fault(fault)
  fireEvent.click(form.getByRole('button',{name:'否决'}))
  await form.findByText(/提交未确认/)
  expect(form.getByDisplayValue('保留草稿')).toBeTruthy()
  expect(f.jobs.size).toBe(0)
})
