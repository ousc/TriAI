import {Button as UiButton} from '../components/ui/Button'
import {Activity,BookOpen,ClipboardCheck,GitBranch,GitCompare} from 'lucide-react'
import type {Context} from '../api/contracts'
import {navigate,type Route} from '../navigation/routes'
import type {Binding} from './honey/ReplayPanel'
import {usePinTarget,useReturnFocus} from './reading'

export function ChangeLinks({context,page,selection}:{context:Context;page:Route['page'];selection?:string}){
  const focus=useReturnFocus('changes.'+page+'.'+selection)
  if(!selection||!context.changes.includes(selection))return null
  const scope={workspace:context.workspace,release:context.release}
  return <div className="workspace-line" role="group" aria-label={'变更关联页面 · '+selection}>
    <strong>变更 {selection}</strong>
    {page!=='impact'&&<UiButton {...focus('impact')} onClick={()=>navigate({page:'impact',context:scope,selection})}>
      <Activity aria-hidden size={16}/>查看影响</UiButton>}
    {page!=='compare'&&page!=='impact'&&<UiButton {...focus('compare')}
      onClick={()=>navigate({page:'compare',context:scope,selection})}>
      <GitCompare aria-hidden size={16}/>查看版本差异</UiButton>}
    {page!=='review'&&<UiButton {...focus('review')} onClick={()=>navigate({page:'review',context:scope,selection})}>
      <ClipboardCheck aria-hidden size={16}/>复核文档</UiButton>}
  </div>
}

// Only follow a parameter whose role is defined in this relation. Snapshot,
// target and change IDs are different domains even when their numbers match.
const changes=new Set(['R48','R49','R50','R51','R52','R53','R54','R64','R70','R71','R75','R83','R84','R85'])
export function HoneyLinks({context,binding}:{context:Context;binding:Binding}){
  const pin=usePinTarget()
  const focus=useReturnFocus('honey.links.'+binding.honey_id)
  const {workspace,release,relation,args}=binding
  if(!binding.member||!/^[0-9a-f]{64}$/.test(binding.honey_id)||workspace!==context.workspace||release!==context.release||
    binding.rule_version!==context.rule_version)return null
  if(changes.has(relation))return <ChangeLinks context={context} page="honey" selection={args[0]}/>
  const scope={workspace,release}
  function open(page:'knowledge'|'calls',entity:string,target:string){
    pin(page,entity,target)
    navigate({page,context:scope,selection:entity})
  }
  if(relation==='R04'&&args.length===2)return <UiButton {...focus('position')}
    onClick={()=>open('knowledge',args[1],context.targets.length===1?context.targets[0]:'')}>
    <BookOpen size={16} aria-hidden/>查看位置 {args[1]}</UiButton>
  if(args.length!==3||!context.targets.includes(args[0]))return null
  const [target,left,right]=args
  if(relation==='R18')return <div className="workspace-line">
    <UiButton {...focus('site')} onClick={()=>open('knowledge',left,target)}>
      <BookOpen size={16} aria-hidden/>调用点 {left}</UiButton>
    <UiButton {...focus('implementation')} onClick={()=>open('calls',right,target)}>
      <GitBranch size={16} aria-hidden/>追踪实现 {right}</UiButton>
  </div>
  if(relation!=='R09'&&relation!=='R10'&&relation!=='R11')return null
  const [ref,decl]=relation==='R11'?[right,left]:[left,right]
  return <div className="workspace-line">
    <UiButton {...focus('reference')} onClick={()=>open('knowledge',ref,target)}>
      <BookOpen size={16} aria-hidden/>查看引用 {ref}</UiButton>
    <UiButton {...focus('declaration')} onClick={()=>open('knowledge',decl,target)}>
      <BookOpen size={16} aria-hidden/>{relation==='R09'?'候选声明':'查看声明'} {decl}</UiButton>
  </div>
}
