// Explicit demo entry only. Literal matches over the pinned presentation
// samples. No vector index, model, filesystem access or synthetic embeddings.
import { ServiceError } from '../../api/contracts'
import { navigate } from '../../navigation/routes'
import { forVersion, versions } from '../../sample'
import type { SearchHost, SearchHit } from './SearchPage'

export function sampleSearchHost():SearchHost {
  return {
    repositories:['messenger','event-bus'],
    async search(request,signal) {
      if (signal.aborted) throw new ServiceError('CANCELLED')
      const {workspace,release,mode,text,repository,origin,cursor} = request
      const version = versions.find(v=>v.commit===release)
      if (workspace!=='fixture' || !version) throw new ServiceError('NO_RELEASE')
      const scope = {workspace,release}
      const items:SearchHit[] = []
      forVersion(version).forEach((row,index)=>{
        const repo = row.file.startsWith('bus/') ? 'event-bus' : 'messenger'
        if (repository && repo!==repository) return
        function add(kind:SearchHit['origin'],fragment:string,label:string,excerpt:string) {
          if (origin && origin!==kind) return
          if (!label.includes(text) && !excerpt.includes(text)) return
          items.push({...scope,repository:repo,origin:kind,entity:String(index+256),fragment,
            label,excerpt,score:1,channel:'exact',reason:label.includes(text)?'标题匹配':'原文匹配'})
        }
        add('code',String(1000+index),row.name+' · '+row.file+':'+row.line,row.excerpt.join('\n'))
        add('runtime',String(1000+index),row.event,row.name+' · '+row.time+' ms')
        if (row.name==='receive' && version.branch==='main') {
          add('document','27','EVENT.md · 消息接收','dispatch(data);')
        }
      })
      const fingerprint = JSON.stringify([workspace,release,mode,text,repository,origin])
      const offset = cursor===undefined ? 0 : items.findIndex((_,i)=>fingerprint+i===cursor)
      if (offset<0) throw new ServiceError('BAD_CURSOR')
      const end = offset+5
      return {...scope,channels:{text:null,vector:null},coverage:'partial',
        items:items.slice(offset,end),next_cursor:end<items.length?fingerprint+end:null}
    },
    locate({workspace,release,origin,entity,fragment}) {
      const context = {workspace,release}
      if (origin==='runtime') {
        const version = versions.find(v=>v.commit===release)
        const row = version && forVersion(version).find((_,i)=>String(1000+i)===fragment && String(i+256)===entity)
        if (workspace==='fixture' && row) return {
          title:row.event+' · '+release,
          text:row.file+':'+row.line+' · '+row.name+'\n开始 '+row.time+' ms · 持续 '+row.duration+' ms',
        }
        return
      }
      navigate({page:'knowledge',context,selection:JSON.stringify(['1',entity])})
    },
  }
}
