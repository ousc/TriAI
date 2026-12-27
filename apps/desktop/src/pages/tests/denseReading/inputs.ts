import type { TimedEvent } from '../../calls/EventTimeline'
import type { CallHost,CallEdge } from '../../calls/CallHierarchy'
import type { CompareHost,Difference } from '../../compare/ComparePage'

export const context={workspace:'load',release:'baseline'}
export const count=8192
export function events(n=count):TimedEvent[] {
  return Array.from({length:n},(_,i)=>{
    const start=90071992547409930n+BigInt(Math.floor(i/4))
    return {id:'e'+i,run:'A',clock:'monotonic',name:'接收',process:'p'+(i%8),thread:'t'+(i%64),
      start:String(start),end:String(start+BigInt(i%6)),honey:'h'+i}
  })
}

export const matrix:CompareHost={
  releases:()=>['baseline','candidate'],
  read:async request=>{
    const differences=Array.from({length:count},(_,i):Difference=>({
      id:'row-'+i,repository:'client',symbol:'send',relation:'api-'+i,
      before:{value:request.release+'-'+i,honey:'before-'+i},
      after:{value:request.other_release+'-'+i+' · '+'限定名称/'.repeat(32),honey:'after-'+i},
      status:i%2?'changed':'same',continuity:[],
    }))
    return {...request,next_cursor:null,coverage:'complete',differences}
  },
}

export const pages=6, size=64
export const calls:CallHost={
  roots:()=>[{name:'root',target:'t',symbol:'root'}],
  read:async request=>{
    const page=Number(request.cursor??0)
    const root=request.symbol==='root'
    const start=root?page*size:0
    // Each following page repeats the preceding boundary row.
    const items=Array.from({length:root?size+Number(page>0):1},(_,offset):CallEdge=>{
      const index=start+offset-Number(page>0)
      const name=root?'f'+index:request.symbol+'.child'
      return {caller:request.symbol,callee:name,site:'site-'+name,honey_id:'h-'+name,
        hop:{target:'t',name,repository:'lib',commit:'c',location:'file:1',implementations:[],events:[]}}
    })
    return {workspace:request.workspace,release:request.release,items,coverage:'complete',
      next_cursor:root && page+1<pages?String(page+1):null}
  },
}
