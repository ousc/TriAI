import type {Fact} from './model'

/** Local integer references are scoped to one repository revision. Directory
 * ancestry is a browsing projection, never a call or a proof of membership. */
export type HierarchyNode={
  path:string;parent:number|null;kind:'subsystem'|'group'|'package'|'component'
  fact?:string;sample?:string;source?:[path:string,line:number,text:string]
}
export type Hierarchy={
  schema:1;repo:string;commit:string;config:string;rules:string;revision:string
  nodes:HierarchyNode[];shared:[path:string,owners:number[]][]
}

function check(ok:unknown):asserts ok{
  if(!ok)throw Error('组件层级与仓库版本或来源不符。')
}
export function validateHierarchy(rows:Hierarchy[],facts:Fact[],pins:Map<string,string>,files:Map<string,Set<string>>,
  cite:(repo:string,commit:string,path:string,num:number,last:number|undefined,quote:string)=>void){
  check(Array.isArray(rows)&&rows.length===pins.size)
  const seen=new Set<string>()
  const declarations=new Map<string,Fact>()
  const members=new Map<string,Set<string>>()
  const key=(repo:string,id:string)=>JSON.stringify([repo,id])
  for(const f of facts){
    const id=key(f.repo,f.subject)
    if(f.kind==='component'){
      check(!declarations.has(id))
      declarations.set(id,f)
    }
    if(f.status!=='declared')continue
    if(!members.has(id))members.set(id,new Set())
    if(f.kind==='member')members.get(id)!.add(f.object)
    if(f.kind==='component'&&f.attrs.members)for(const path of JSON.parse(f.attrs.members))members.get(id)!.add(path)
  }
  for(const row of rows){
    check(row.schema===1&&pins.get(row.repo)===row.commit&&!seen.has(row.repo)&&typeof row.config==='string'&&
      [row.revision,row.rules].every(x=>typeof x==='string'&&/^[a-f0-9]{64}$/.test(x))&&Array.isArray(row.nodes)&&Array.isArray(row.shared))
    seen.add(row.repo)
    const paths=files.get(row.repo)!,dirs=new Set<string>()
    const ownership=new Map<string,number[]>()
    row.nodes.forEach((n,i)=>{
      check(typeof n.path==='string'&&(n.path===''||n.path.split('/').every(p=>p&&p!=='.'&&p!=='..')))
      if(n.parent!==null){
        const parent=row.nodes[n.parent]
        check(Number.isSafeInteger(n.parent)&&n.parent>=0&&n.parent<i&&parent.fact===undefined&&
          (parent.path===n.path?!!n.fact:n.path.startsWith(parent.path+'/')))
      }else check(n.kind==='subsystem')
      if(n.fact!==undefined){
        const id=key(row.repo,n.fact),f=declarations.get(id)
        check(f&&n.parent!==null&&row.nodes[n.parent].path===n.path&&f.evidence[0].file.config===row.config&&
          n.kind===(f.attrs.kind==='package'?'package':'component'))
        const path=f.evidence[0].file.path
        check(n.path===path.slice(0,Math.max(0,path.lastIndexOf('/'))))
        declarations.delete(id)
        for(const file of members.get(id)??[]){
          if(!ownership.has(file))ownership.set(file,[])
          ownership.get(file)!.push(i)
        }
      }else{
        check(n.kind===(n.parent===null?'subsystem':'group')&&!dirs.has(n.path))
        dirs.add(n.path)
        check(n.sample&&paths.has(n.sample)&&(!n.path||n.sample.startsWith(n.path+'/')))
      }
      if(n.source){
        const [path,line,quote]=n.source
        check(path===n.sample)
        cite(row.repo,row.commit,path,line,undefined,quote)
      }
    })
    for(const [file,owners] of row.shared){
      const wanted=ownership.get(file)
      check(paths.has(file)&&wanted&&wanted.length>1&&JSON.stringify(wanted)===JSON.stringify(owners))
      ownership.delete(file)
    }
    check(![...ownership.values()].some(v=>v.length>1))
  }
  check(!declarations.size)
}
