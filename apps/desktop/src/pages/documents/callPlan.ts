import type {FileEntry} from './library'
import {bodies} from './usageBody'
import {outline} from './outline'
import {resolveLocal} from './callBinding'
import {treeBodies} from './treeBodies'

export type Head={name:string;line:number;column:number}
export type Call={symbol:string;line:number;column:number;target?:Head}
export type Plan={heads:Head[];rows:{head:Head;calls:Call[]}[]}
export const here=(a:Head,b:Head)=>a.name===b.name&&a.line===b.line&&a.column===b.column
// Paths live on the pinned manifest. Shared blob records never own a path.
export async function callPlan(file:FileEntry,parsed?:ReturnType<typeof bodies>):Promise<Plan>{
  const bodiesInFile=parsed??await treeBodies(file)??bodies(file)
  const heads=bodiesInFile.map(row=>row.head)
  const coords=new Set(heads.map(h=>h.line+':'+h.column))
  for(const {name,line,column,kind} of outline(file.name,file.md)){
    if((kind==='函数'||kind==='方法')&&!coords.has(line+':'+column))heads.push({name,line,column})
  }
  const byName=new Map<string,Head[]>()
  for(const head of heads){
    const values=byName.get(head.name)??[]
    values.push(head)
    byName.set(head.name,values)
  }
  const rows=bodiesInFile.map(({head,calls})=>({head,calls:calls.map(({symbol,line,column})=>{
    const site={symbol,line,column}
    const options=byName.get(symbol)
    const target=options&&resolveLocal(file,site,options)
    return target?{...site,target}:site
  })}))
  return {heads,rows}
}
