// Explicit demo entry only. This host makes no OS or network calls.
import { ServiceError, type Release } from '../../api/contracts'
import { forVersion, versions } from '../../sample'
import type { BindingHost, Configuration } from '../repositories/BindingEditor'
import type { HistoryHost } from '../versions/ReleasePicker'
import type { Declaration, ReadKnowledge } from '../knowledge/SymbolReader'
import { sampleSearchHost } from '../search/sampleSearchHost'
import { sampleAuxiliary } from '../sampleAuxiliary'
import { sampleAnalysis } from '../sampleAnalysis'
import type { Catalog, RepositoryHost } from '../repositories/RepositoryList'
import type { Summary } from './Overview'
import {sampleSynchronization} from '../repositories/sampleSync'

export function sampleHost(scenario='') {
  const available = [
    {id:'messenger', name:'messenger', path:'样本目录 / '+(scenario==='long'?'知识索引/'.repeat(48):'')+'messenger'},
    {id:'event-bus', name:'event-bus', path:'样本目录 / event-bus'},
  ]
  let catalog: Catalog = {revision:'0', repositories:scenario==='empty'?[]:available}
  let published = scenario!=='empty'
  let sequence = 0
  function check(revision: string) {
    if (revision !== catalog.revision) throw new ServiceError('STALE_PARENT')
  }
  const repositories: RepositoryHost = {
    synchronization:scenario==='sync'?sampleSynchronization():undefined,
    async list() { return catalog },
    async pickDirectory() {
      return (available.find(repo => !catalog.repositories.includes(repo)) ?? available[0]).id
    },
    async bind({revision,handle}) {
      check(revision)
      const repo = available.find(item => item.id === handle)
      if (!repo) throw new ServiceError('FORBIDDEN')
      if (catalog.repositories.includes(repo)) return {catalog,id:repo.id,status:'duplicate'}
      catalog = {revision:String(++sequence), repositories:[...catalog.repositories,repo]}
      return {catalog,id:repo.id,status:'added'}
    },
    async unbind({revision,id}) {
      check(revision)
      catalog = {revision:String(++sequence), repositories:catalog.repositories.filter(item => item.id !== id)}
      return catalog
    },
  }
  const refs = versions.flatMap(v => [
    {repository:'messenger',branch:v.branch,commit:v.commit},
    {repository:'event-bus',branch:v.branch,commit:v.bus},
  ])
  let configuration: Configuration = {
    revision:'0',profile:'debug',profiles:['debug','release'],refs,
    mounts:[{...refs[0],slot:'root'},{...refs[1],slot:'bus'},{...refs[3],slot:'legacy-bus'}],
  }
  const bindings: BindingHost = {
    async read() { return {...configuration,revision:catalog.revision} },
    async save({revision,mounts,profile}) {
      check(revision)
      if (mounts.some(m => !catalog.repositories.some(repo => repo.id === m.repository) ||
        !refs.some(r => r.repository === m.repository && r.branch === m.branch && r.commit === m.commit))) {
        throw new ServiceError('STALE_PARENT')
      }
      catalog = {...catalog,revision:String(++sequence)}
      configuration = {...configuration,revision:catalog.revision,profile,mounts}
      return configuration
    },
  }
  const history: HistoryHost = {
    async history({workspace}) {
      return {workspace,releases:versions.map(v => v.commit),next_cursor:null,
        details:new Map(versions.map(v => [v.commit,{commit:v.commit,profile:'debug',dependencies:[v.dependency]}]))}
    },
    subscribe(_,notify) {
      notify(versions[0].commit)
      return () => {}
    },
  }
  const knowledge:ReadKnowledge = async scope => {
    const version = versions.find(v => v.commit === scope.release)
    if (!version || scope.workspace !== 'fixture') throw new ServiceError('NO_RELEASE')
    return {...scope,coverage:'partial',declarations:forVersion(version).map((row,i):Declaration => ({
      declaration:String(256+i),target:'1',module:row.file.startsWith('bus/') ? 'event-bus' : 'messenger',
      signature:row.excerpt[0],location:row.file+':'+row.line,honey:String(1000+i),references:[],
      fragments:row.name !== 'receive' ? [] : [{
        document:'EVENT.md',revision:'d2',section:'消息接收',anchor:'receive',fragment:'27',
        bytes:['0','15'] as const,text:'dispatch(data);',
        applicability:version.branch === 'main' ? 'applies' : 'outside',
        recheck:version.branch !== 'main',supersedes:'d1',reviewItem:'31',
        relations:[{kind:'example',label:'dispatch',decision:'confirmed'},
          {kind:'concept',label:'消息路由',decision:'candidate'}],
      }],
    }))}
  }
  return {
    ...sampleAuxiliary(),
    ...sampleAnalysis(),
    workspace:'fixture', generation:'1', repositories,
    ready:()=>published,
    async publishInitial(signal:AbortSignal) {
      if (signal.aborted) throw new ServiceError('CANCELLED')
      if (catalog.repositories.length!==available.length) throw new ServiceError('INVALID_BASE')
      published=true
      return {workspace:'fixture',release:versions[0].commit}
    },
    bindings,history,knowledge,search:sampleSearchHost(),
    async overview(scope:Release):Promise<Summary> {
      const version = versions.find(v => v.commit === scope.release)
      if (!version || scope.workspace !== 'fixture') throw new ServiceError('NO_RELEASE')
      return {
        ...scope, pending:null, target:null,
        mounts:[
          {slot:'root',repository:'messenger',commit:version.commit,languages:[{name:'Rust',coverage:'complete'}]},
          {slot:'bus',repository:'event-bus',commit:version.bus,languages:[{name:'Rust',coverage:'partial'}]},
        ],
      }
    },
  }
}
