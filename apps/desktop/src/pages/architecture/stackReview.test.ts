// @vitest-environment node
import {it,expect,vi} from 'vitest'
import {inputId,prepareReview,review,verify} from './stackReview'
import type {Fact} from './model'
const repo='library',commit='ab'.repeat(20)
function row(name:string):Fact{
  return {stage:'AR02',repo,subject:name,object:name,target_repo:'',condition:'',gap:'',kind:'component',
    attrs:{root:'src',kind:'library'},status:'declared',evidence:[
      {file:{repo,commit,config:'def',path:'manifest'},start:0,end:6,line:name==='alpha'?1:2,text:'lib '+name}
    ]}
}
function fixture(){
  const item={id:'alpha',name:'alpha',kind:'library',role:'',sources:[],files:[],dependencies:[]}
  const snapshot={repositories:[{repo,commit,files:['manifest']}],links:[],release:commit,warnings:[],
    texts:{[repo+'/'+commit+'/manifest']:'lib alpha\nlib beta'},architecture:[row('alpha'),row('beta')]}
  return {snapshot,task:()=>prepareReview(snapshot,repo,item)!}
}
function store(){
  const values=new Map<string,string>()
  return {getItem:(k:string)=>values.get(k)??null,setItem:(k:string,v:string)=>{values.set(k,v)}}
}
const agent={provider:'codex' as const,model:'local',effort:''}
it('rejects stale source text, duplicate components, unknown responsibilities and unbound evidence',()=>{
 const {snapshot,task}=fixture()
 const t=task()
 expect(t.peers.map(p=>p.id)).toEqual(['beta'])
 for(const invalid of [[-1,0,0],[null,null,0],[3,0,1],[null,1,null],[null,0,null],[1,0,'foreign']])
   expect(()=>verify(t,invalid)).toThrow()
 snapshot.architecture[1].evidence[0].file.commit='outdated'
 expect(task().peers).toEqual([])
 snapshot.architecture.push(row('alpha'))
 expect(task()).toBeUndefined()
 snapshot.architecture.pop()
 snapshot.architecture[0].evidence[0].text='bogus'
 expect(task()).toBeUndefined()
})
it('revalidates abstentions after new reads even on ambiguous peers',async()=>{
 const {task,snapshot}=fixture()
 const other=snapshot.architecture.pop()!
 const first=await inputId(task())
 snapshot.architecture.push(other)
 const next=await inputId(task())
 expect(next).not.toBe(first)
 snapshot.architecture.push(other)
 expect(task().peers).toEqual([])
 expect(await inputId(task())).not.toBe(first)
 snapshot.architecture.pop()
 expect(await inputId(task())).toBe(next)
})
it('replays the exact result without a second model request and keeps the snapshot intact',async()=>{
 const {task,snapshot}=fixture()
 const before=JSON.stringify(snapshot)
 const key=await inputId(task()),db=store()
 const send=vi.fn(async()=>'[2,0,0]')
 const run=()=>review(task(),key,agent,new AbortController().signal,send,db)
 const first=await run()
 expect(first.result.peer?.id).toBe('beta')
 expect(await run()).toEqual(first)
 expect(send).toHaveBeenCalledTimes(1)
 expect(JSON.stringify(snapshot)).toBe(before)
})
it('cancelled calls cannot publish late or resend an unconfirmed attempt',async()=>{
 const {task}=fixture()
 const key=await inputId(task()),db=store(),control=new AbortController()
 const send=vi.fn(async()=>{control.abort();return '[2,0,0]'})
 await expect(review(task(),key,agent,control.signal,send,db)).rejects.toThrow()
 await expect(review(task(),key,agent,new AbortController().signal,send,db)).rejects.toThrow('unconfirmed')
 expect(send).toHaveBeenCalledTimes(1)
})
