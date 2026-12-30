// @vitest-environment node
import {it,expect,vi} from 'vitest'
import {explorer} from './AtlasCalls'
import type {Plan} from '../documents/callPlan'

const files=new Map<string,{body:string;plan:Plan}>()
vi.mock('../documents/Source',()=>({readPinnedSource:async (_:unknown,path:string)=>files.get(path)}))
vi.mock('../documents/Usages',()=>({lookup:async()=>({items:[{path:'other.ts',kind:'call'},{path:'main.ts',kind:'call'},
  {path:'lib.ts',kind:'declaration'},{path:'unrelated.ts',kind:'declaration'}],truncated:false})}))

it('follows the exact imported call in both directions, excluding unrelated same-name definitions and callers',async()=>{
 const head={line:1,column:17,name:'add'}
 const owner={line:2,column:10,name:'run'}
 const call={line:2,column:17,symbol:'add'}
 for(const name of ['lib','unrelated']){
   files.set(name+'.ts',{body:'export function add(n:number){}',plan:{heads:[head],rows:[{head,calls:[]}]}})
   files.set(name==='lib'?'main.ts':'other.ts',{body:"import {add} from './"+name+"';\nfunction run(){ add(1); }",
     plan:{heads:[owner],rows:[{head:owner,calls:[call]}]}})
 }
 const run=explorer({name:'project',commit:'abc'},new AbortController().signal)
 const out=await run({symbol:'run',head:{path:'main.ts',...owner}},'out')
 const inbound=await run(out.children[0],'in')
 expect(inbound.head?.path).toBe('lib.ts')
 expect(inbound.children.map(x=>x.head?.path)).toEqual(['main.ts'])
 expect(inbound.children[0].edge).toEqual({path:'main.ts',line:2,column:17})
})
it('returns only the enclosing caller when a site has no provable target',async()=>{
 const owner={line:1,column:10,name:'run'}
 const call={line:1,column:19,symbol:'add'}
 files.set('a.ts',{body:'function run(){ x.add(1); }',plan:{heads:[owner],rows:[{head:owner,calls:[call]}]}})
 const run=explorer({name:'project',commit:'abc'},new AbortController().signal)
 const node={symbol:'add',head:{path:'a.ts',...call}}
 const inbound=await run(node,'in')
 expect(inbound.children.map(x=>x.symbol)).toEqual(['run'])
 expect(inbound.head).toBeUndefined()
 expect((await run(node,'out')).children).toEqual([])
})
