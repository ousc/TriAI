// Demo-only projections. No writes to a service and no replay simulation.
import { ServiceError, type Release } from '../api/contracts'
import { forVersion, versions } from '../sample'
import { navigate } from '../navigation/routes'
import type { AuxiliaryHost } from './auxiliary'
import type { Anchor } from './honey/SourceViewer'

export function sampleAuxiliary():AuxiliaryHost {
  const grant=new AbortController()
  function check(scope:Release) {
    const version=versions.find(v=>v.commit===scope.release)
    if (grant.signal.aborted || scope.workspace!=='fixture') throw new ServiceError('FORBIDDEN')
    if (!version) throw new ServiceError('NO_RELEASE')
    return version
  }
  function record(context:Release,id:string) {
    const version=check(context)
    const rows=forVersion(version)
    const index=rows.findIndex((_,i)=>String(1000+i)===id)
    if (index===-1) throw new ServiceError('BAD_SOURCE')
    const row=rows[index]
    const revision=row.file.startsWith('bus/')?version.bus:version.commit
    const objects=[row.excerpt.join('\n'),row.event+' · '+row.time+' ms · '+row.duration+' ms']
      .map((text,i)=>{
        const bytes=new TextEncoder().encode(text)
        const anchor:Anchor={kind:i?'runtime':'code',object:id+'-'+i,revision,
          location:i?'样本事件 '+index:row.file+':'+row.line,start:'0',end:String(bytes.length)}
        return {anchor,bytes}
      })
    return {objects,row,index}
  }
  return {
    grant:grant.signal,
    honey:{
      async explain({workspace,release,subject}) {
        if (!('honey_id' in subject)) throw new ServiceError('BAD_QUERY')
        const {honey_id}=subject
        const {objects,row,index}=record({workspace,release},honey_id)
        return {workspace,release,honey_id,rule_version:'triai/1',member:true,relation:'R07',
          args:['1','0',String(256+index)],scope:'样本声明 · '+row.name,
          support:[{label:row.name,anchor:objects[0].anchor},{label:row.event,anchor:objects[1].anchor}],
          against:[],tables:['targetUnit','memberOf','buildPath','validTarget','requiresFlag','optionAt',
            'fileIn','byteSize','rangeAt','lexical'],
          premises:[{rule:'R05',description:'文件属于当前目标'},{rule:'R04',description:'声明位置落在原文范围内'}]}
      },
      archive:{
        grant:grant.signal,
        async read({workspace,release,honey_id,anchor}) {
          const found=record({workspace,release},honey_id).objects.find(o=>o.anchor.object===anchor.object)
          if (!found) throw new ServiceError('BAD_SOURCE')
          return {workspace,release,honey_id,object:found.anchor.object,revision:found.anchor.revision,
            bytes:found.bytes,offset:'0',size:String(found.bytes.length),more:false}
        },
      },
    },
    review:{
      async read(scope) {
        const version=check(scope)
        return {...scope,revision:'d2',groups:[{
          title:'消息路由',snapshot:'2',fragment:'27',claim:'30',original:'dispatch(data);',
          applicable:version.branch==='main',r69:false,
          candidates:[{id:'31',task:'32',proposal:'关联消息路由概念',status:version.branch==='main'?'pending':'invalid',
            allowed:[],history:[],r68:false}],
        }]}
      },
      locate({workspace,release,honey_id}) {
        navigate({page:'honey',context:{workspace,release},selection:honey_id})
      },
    },
    integrations:{
      async read(scope) {
        check(scope)
        const client={configured:false,connection:'unknown',handshake:false,source:false,skill:'absent'} as const
        return {...scope,clients:{codex:client,claude:client,cursor:client}}
      },
      copy:template=>navigator.clipboard.writeText(template),
    },
    tasks:{
      subscribe(scope,update) {
        const version=check(scope)
        update({...scope,sequence:'1',target:version.commit,tasks:[{id:'demo',target:version.commit,stage:'样本发布',
          status:'published',diagnostics:[],allowed:[],published:version.commit}]})
      },
    },
    settings:{
      async read(scope) {
        check(scope)
        return {...scope,connected:true,generation:'1',readSource:true,canRevoke:true}
      },
      async revoke(scope) {check(scope);grant.abort()},
    },
  }
}
