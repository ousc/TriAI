import planText from '../../../../../tools/rules/plan.json?raw'
import {ServiceError,type Service,type Release} from '../../api/contracts'
import type {Expression} from '../../api/generated'
import type {CallSource} from '../../api/callSource'
import type {HoneyHost} from './HoneyPage'

// The same model and read sets embedded in the triai/1 evaluator. A read
// set is the rule's dependency scope, not an execution trace.
type Rule={name:string;params:string[];reads:string[]}
const plan: {schema:string;format:string;rules:Rule[]}=JSON.parse(planText)
const rules=new Map(plan.rules.map(rule=>[rule.name,rule]))
const definitions=new Map<string,{formula:string;description:string}>()
const files=import.meta.glob<string>('../../../../../lean/model/[A-H].rules',{query:'?raw',import:'default',eager:true})
for(const source of Object.values(files)){
  for(const line of source.split(/\r?\n/)){
    const [signature,formula,description]=line.split('|')
    if(formula&&description)definitions.set(signature.split(' ')[0],{formula,description})
  }
}
export type Detail={
  service:Service
  claim?:{snap:string;id:string}
  query?:string
}

function invalid():never{throw new ServiceError('BAD_FRAME')}
const names:Record<string,string>={
  snap:'快照',claim:'主张',ev:'陈述',query:'查询',dep:'依赖',rule:'规则',t:'构建目标',
  file:'文件',pos:'位置',site:'调用点',impl:'实现',change:'变更',runId:'批次',send:'发送',
}
function describe(rule:Rule,args:string[]){
  const own=definitions.get(rule.name)
  const premises:{rule:string;description:string}[]=[]
  if(own){
    premises.push({rule:rule.name+' · '+own.description,description:own.formula})
    const direct=new Set(Array.from(own.formula.matchAll(/\b(\w+)\(/g),m=>m[1]))
    for(const key of direct){
      const child=definitions.get(key)
      if(child&&key!==rule.name)premises.push({rule:key+' · '+child.description,description:child.formula})
    }
  }
  const scope=rule.params.map((key,i)=>(names[key]??key)+' '+args[i]).join(' · ')
  return {scope,premises,tables:rule.reads}
}

export function knowledge(service:Service,context:Release,version:string,source?:CallSource):HoneyHost{
  const {workspace,release}=context
  return {source,native:true,async explain(request,signal){
    if(request.workspace!==workspace||request.release!==release||request.view!=='summary')invalid()
    const reply=await service.call('explain',request,signal)
    const {result,rule_version}=reply
    if(reply.workspace!==workspace||reply.release!==release||version!==rule_version||
       version!==plan.schema||plan.format!=='triai-plan/1'||result.view!=='summary')invalid()
    const {relation,args,member,honey_id}=result
    const subject=request.subject
    if('honey_id' in subject?honey_id!==subject.honey_id:
      relation!==subject.relation||JSON.stringify(subject.args)!==JSON.stringify(args))invalid()
    const rule=rules.get(relation)
    if(!rule||!/^R\d\d$/.test(relation)||!args.every(x=>/^(0|[1-9]\d*)$/.test(x)))invalid()
    if(rule.params.length!==args.length)invalid()
    const support:{label:string}[]=[],against:{label:string}[]=[]
    const detail:Detail={service}
    const snap=args[rule.params.indexOf('snap')]
    const id=args[rule.params.indexOf('claim')]
    if(relation==='R44')detail.query=args[0]
    if(snap!==undefined&&id!==undefined){
      detail.claim={snap,id}
      // R42 visibility alone does not imply scopeOf + enabledIn. Ask
      // for each applicable polarity and for a positive certificate.
      const ask=async(query:Expression)=>{
        const answer=await service.call('query',{workspace,release,request:{op:'ask',query}},signal)
        if(answer.workspace!==workspace||answer.release!==release||answer.result.op!=='ask'||
          typeof answer.result.member!=='boolean')invalid()
        return answer.result.member
      }
      const state=(n:string):Expression=>['atom','R46',snap,id,n]
      const positive=await ask(['either',state('1'),state('3')])
      const negative=await ask(['either',state('2'),state('3')])
      const proved=await ask(['atom','R47',snap,id])
      const code=String(Number(positive)+2*Number(negative))
      const conflict=(positive||proved)&&negative
      if((relation==='R46'&&member!==(code===args[2]))||
        (relation==='R47'&&member!==proved)||(relation==='R78'&&member!==conflict)||
        (relation==='R43'&&member!==(positive||negative)))invalid()
      if(positive)support.push({label:'R46 · 适用的正向陈述'})
      if(negative)against.push({label:'R46 · 适用的反向陈述'})
      if(proved)support.push({label:'R47 · 可复核的正向推导'})
    }
    return {workspace,release,rule_version,relation,args,member,honey_id,detail,
      support,against,...describe(rule,args)}
  }}
}
