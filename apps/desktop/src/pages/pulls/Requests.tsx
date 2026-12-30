import {BrowserNavigation,useSessionTab} from '../../navigation/useSessionTab'
import {routeTo,useBrowserRoute,sourceLocation} from '../../navigation/browserRoute'
import {PullReferences} from '../../browser-dev/PullReferences'
import {useContext} from 'react'
import {Account as WorkspaceUser} from '../../web/UserSettings'
import {forwardRef,useEffect,useId,useMemo,useRef,useState,type ReactNode} from 'react'
import {type LucideProps,ArrowLeft,GitBranch,ListTree,MessageSquare,ChevronLeft,ChevronRight,FileCode2,FileText,GitPullRequest,RefreshCw,Search} from 'lucide-react'
import {Button} from '@/preview/ui/button'
import Tabs from '@/preview/kokonutui/smooth-tab'
import {motion} from 'motion/react'
import github from '../../ui/clients/github.svg?inline'
import gitcode from '../../components/ui/gitcode.svg?inline'
import {Input} from '../../components/ui/Fields'
import AIDiffReview,{type DiffLine} from '../../components/kokonutui/ai-diff-review'
import {DirectoryTree,DirectoryRow} from '../../components/kokonutui/ai-file-tree'
import {Body} from '../documents/Body'
import {entry,parse} from '../documents/library'
import Catalog from './Catalog'
import {Account,type AccountStatus} from './Accounts'
import {Graph} from './Graph'
import {KnowledgeJoin, type KnowledgeActions} from './KnowledgeJoin'
import {api,errorLabel,type Changed,type Provider,type Session} from './client'
import '../repositories/revision-tree.css'
import './pulls.css'
import './requests-preview.css'

import {takePullTarget,object,oid,isDocument,pull,file,pair,type Pull} from '../assistant/pullActions'
type Row=Record<string,unknown>
type Review={title?:string;headRepo:string;targetRepo:string;head:string;target:string;base:string;headRef:string;targetRef:string;files:Changed[];complete:boolean}
async function loadReview(provider:Provider,pr:Pull,signal:AbortSignal):Promise<Review>{
  const {repo,number}=pr
  const request=(op:string,extra:Row={})=>{
    signal.throwIfAborted()
    return api<unknown>(provider,op,{repo,number,...extra})
  }
  const view=await request('view')
  const start=pair(view,pr)
  const {head,target}=start
  const files:Changed[]=[]
  const paths=new Set<string>()
  let complete=true
  // GitCode's files endpoint returns one array. GitHub stops at 3,000 files.
  for(let page=1;;page++){
    const result=await request('files',{page})
    if(!Array.isArray(result))throw 'FORMAT'
    for(const value of result){
      const item=file(value)
      if(paths.has(item.path))throw 'STALE'
      paths.add(item.path)
      files.push(item)
    }
    if(provider==='gitcode'||result.length<100||files.length===start.count)break
    if(page===30){complete=false;break}
  }
  if(start.count!==undefined&&files.length!==start.count) complete=false
  let base=''
  try{
    const comparison=object(await request('compare',{base:target,head}))
    base=oid(object(comparison.merge_base_commit).sha)
  }catch(error){
    if(error!=='ABSENT')throw error
  }
  // File lists are served by PR number, so reject a moved tip on either side.
  const end=pair(await request('view'),pr)
  if(head!==end.head||target!==end.target||start.count!==end.count||
    start.headRepo!==end.headRepo||start.targetRepo!==end.targetRepo||
    start.headRef!==end.headRef||start.targetRef!==end.targetRef)throw 'STALE'
  return {...start,base,files,complete,title:typeof object(view).title==='string'?String(object(view).title):undefined}
}

function treeOf(files:Changed[]){
  type Tree={children:Map<string,Tree>;file?:Changed;path:string}
  const root:Tree={children:new Map(),path:''}
  for(const file of files){
    let node=root
    for(const name of file.path.split('/')){
      if(!node.children.has(name))node.children.set(name,{children:new Map(),path:node.path+'/'+name})
      node=node.children.get(name)!
    }
    node.file=file
  }
  return root
}
function Files({files,current,choose}:{files:Changed[];current:Changed;choose:(file:Changed)=>void}){
  const description=useId()
  const [term,search]=useState(''),[closed,fold]=useState(new Set<string>())
  const items=useMemo(()=>treeOf(files.filter(x=>x.path.toLowerCase().includes(term.trim().toLowerCase()))),[files,term])
  function rows(tree:ReturnType<typeof treeOf>,depth:number):ReactNode{
    return Array.from(tree.children,([name,node])=>{
      while(!node.file && node.children.size===1){
        const [part,child]:[string,ReturnType<typeof treeOf>]=node.children.entries().next().value!
        if(child.file)break
        name+='/'+part
        node=child
      }
      const expanded=node.children.size?!closed.has(node.path):undefined
      return <DirectoryRow key={node.path} name={name} depth={depth} expanded={expanded} selected={node.file===current}
        activate={()=>{
          if(node.file)choose(node.file)
          if(node.children.size){
            const next=new Set(closed)
            if(expanded)next.add(node.path);else next.delete(node.path)
            fold(next)
          }
        }}>{expanded&&rows(node,depth+1)}</DirectoryRow>
    })
  }
  return <div className="pr-files">
    <h2 id={description}><FileCode2/>变更文件 <small>{files.length}</small></h2>
    {files.length>6&&<label className="pr-filter"><Search aria-hidden/><Input aria-label="搜索变更文件" placeholder="搜索文件" value={term} onChange={e=>{search(e.target.value);fold(new Set())}}/></label>}
    {items.children.size?<DirectoryTree description={description}>{rows(items,0)}</DirectoryTree>:<span>没有匹配文件</span>}
  </div>
}
function diff(patch:string){
  let before=0,after=0
  return patch.split('\n').map(line=>{
    const range=line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/)
    const type:DiffLine['type']=range?'change':line.startsWith('+')?'add':line.startsWith('-')?'remove':'context'
    if(range){before=Number(range[1]);after=Number(range[2])}
    const numbered=!range&&!line.startsWith('\\')&&!!line
    return {left:numbered&&type!=='add'?before++:null,right:numbered&&type!=='remove'?after++:null,
      type,text:numbered?line.replace(/^[ +\-]/,''):line}
  })
}
function Markdown({provider,repo,path,revision}:{provider:Provider;repo:string;path:string;revision:string}){
  const [document,set]=useState<ReturnType<typeof parse>|string>()
  const [anchor,jump]=useState('')
  useEffect(()=>{
    let live=true
    const timer=setTimeout(()=>{
      void api<{content:string}>(provider,'contents',{repo,ref:revision,path}).then(async raw=>{
        if(!live)return
        const bytes=Uint8Array.from(atob(raw.content),c=>c.charCodeAt(0))
        const md=new TextDecoder('utf-8',{fatal:true}).decode(bytes)
        const result=parse(await entry(path,md))
        if(live)set(result)
      }).catch(e=>{if(live)set(errorLabel(e))})
    },0)
    return ()=>{live=false;clearTimeout(timer)}
  },[provider,repo,path,revision])
  if(!document)return <span role="status">读取中…</span>
  if(typeof document==='string')return <span role="alert">{document}</span>
  const index=document.parts.findIndex(x=>x.id===anchor)
  return <div>
    {index>=0&&<Button variant="ghost" onClick={()=>jump('')}><ChevronLeft/>全文</Button>}
    <div className="pr-reading" key={anchor}>
      <Body doc={document} all={[document]} jump={jump} body={index<0?document.md:document.lines.slice(document.parts[index].line-1).join('\n')}/>
    </div>
  </div>
}

function Patch({item,provider,repo,base,head}:{item:Changed;provider:Provider;repo:string;base:string;head:string}){
  const [preview,setPreview]=useState(false)
  const removed=['removed','deleted'].includes(item.status)
  const revision=removed?base:head
  const path=removed?item.previous||item.path:item.path
  const [shown,more]=useState(300)
  const lines=useMemo(()=>diff(item.patch),[item.patch])
  const totals=useMemo(()=>lines.reduce((acc,line)=>{
    if(line.type==='add')acc.add++
    if(line.type==='remove')acc.remove++
    return acc
  },{add:0,remove:0}),[lines])
  const Icon=isDocument(item.path)?FileText:FileCode2
  return <div className="pr-file">
    <div className="pr-bar"><Icon aria-hidden/><bdi>{item.previous&&item.previous!==item.path?item.previous+' → ':''}{item.path}</bdi>
      {item.patch&&<span className="pr-delta" aria-label={'新增 '+totals.add+' 行，删除 '+totals.remove+' 行'}><span>+{totals.add}</span><span>−{totals.remove}</span></span>}
      <small>{({added:'新增',removed:'删除',deleted:'删除',renamed:'重命名',modified:'修改'} as Record<string,string>)[item.status]}</small>
      {repo&&revision&&/\.(md|markdown)$/i.test(path)&&<Button variant="outline" size="sm" aria-pressed={preview} onClick={()=>setPreview(!preview)}>
        {preview?'查看差异':removed?'基线原文':'预览'}
      </Button>}
    </div>
    {preview?<Markdown provider={provider} repo={repo} path={path} revision={revision}/>:item.patch?<motion.div className="pr-patch rq-code" initial={{opacity:0}} animate={{opacity:1}}>
      {lines.slice(0,shown).map((line,i)=><div key={i} data-line={line.type} data-side={line.type}>
        <i>{line.left}</i><i>{line.right}</i><AIDiffReview type={line.type} text={line.text}/>
      </div>)}
      {shown<lines.length&&<Button variant="outline" onClick={()=>more(shown+300)}>加载更多</Button>}
    </motion.div>:<span className="pr-muted">无可用文本差异</span>}
  </div>
}
function unauthorized(error:unknown){return error==='AUTH'||error==='EXPIRED'}

function Access({provider,back,children}:{
  provider:Provider;back?:()=>void;children:(expire:()=>void,login?:string)=>ReactNode
}){
  const [status,set]=useState<AccountStatus>()
  const [error,fail]=useState('')
  const [expired,expire]=useState(false)
  const [epoch,retry]=useState(0)
  useEffect(()=>{
    let live=true
    const timer=setTimeout(()=>{
      void api<AccountStatus>(provider,'status').then(value=>{
        if(!live)return
        if(typeof value?.connected!=='boolean')throw 'FORMAT'
        set(value)
      }).catch(e=>{if(live)fail(errorLabel(e))})
    },0)
    return ()=>{live=false;clearTimeout(timer)}
  },[provider,epoch])
  if(status?.connected&&!expired)return <>{children(()=>expire(true),status.login)}</>
  return <div className="pr-access">
    {back&&<Button variant="ghost" onClick={back}><ArrowLeft/>提交请求</Button>}
    {error?<div className="pr-bar"><span role="alert">{error}</span>
      <Button variant="outline" size="sm" onClick={()=>{fail('');retry(n=>n+1)}}>重试</Button>
    </div>:status?<Account id={provider} initial={status} expired={expired}
      onUpdate={next=>{set(next);expire(false)}}/>:<span role="status">读取中…</span>}
  </div>
}

function Detail({provider,pr,session,back,retry,expire,...actions}:KnowledgeActions & {expire:()=>void;provider:Provider;pr:Pull;session?:Session;back:()=>void;retry:()=>void}){
  const [result,set]=useState<Review|string>()
  // Workspace renders can create fresh wrappers. Keep in-flight PR reads intact.
  const checkRef=useRef(actions.getKnowledgeStatus)
  useEffect(()=>{checkRef.current=actions.getKnowledgeStatus},[actions.getKnowledgeStatus])
  const canCheck=Boolean(actions.getKnowledgeStatus)
  const check=useMemo<KnowledgeActions['getKnowledgeStatus']>(()=>canCheck?
    pin=>checkRef.current?.(pin)??Promise.reject('UNAVAILABLE'):undefined,[canCheck])
  const browser=useContext(BrowserNavigation)
  const route=useBrowserRoute()
  const [selected,select]=useState<Changed>()
  function choose(file:Changed){
    if(browser)routeTo({file:file.path})
    else select(file)
  }
  useEffect(()=>{
    const ctrl=new AbortController()
    const timer=setTimeout(()=>{void loadReview(provider,pr,ctrl.signal).then(x=>{if(!ctrl.signal.aborted)set(x)})
      .catch(e=>{
        if(ctrl.signal.aborted)return
        if(unauthorized(e))expire()
        else set(errorLabel(e))
      })
    },0)
    return ()=>{clearTimeout(timer);ctrl.abort()}
  },[provider,pr])
  const heading=(action?: ReactNode)=><div className="head rq-heading">
    <Button variant="ghost" onClick={back}><ArrowLeft/>提交请求</Button>
    <h1>{typeof result==='object'&&result.title||pr.title}</h1>
    {action}
    <Button variant="ghost" size="icon" aria-label="刷新提交请求" title="刷新" onClick={retry}><RefreshCw/></Button>
  </div>
  if(!result)return <>{heading()}<p role="status">核对提交…</p></>
  if(typeof result==='string')return <>{heading()}<p role="alert">{result}</p></>
  const {base,target,head,headRef,targetRef,headRepo,targetRepo,files,complete}=result
  const path=browser?sourceLocation(route)?.path:undefined
  const current=path?files.find(f=>f.path===path):selected??files[0]
  function showRepo(){
    window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:'repositories'}))
    requestAnimationFrame(()=>window.dispatchEvent(new CustomEvent('triai:catalog-search',{detail:pr.repo.split('/').at(-1)})))
  }
  function ask(prompt:string){
    window.dispatchEvent(new CustomEvent('triai:startup-page',{detail:'chat'}))
    window.dispatchEvent(new CustomEvent('triai:ask',{detail:{prompt}}))
  }
  return <div className="pr-detail">
    {heading(current&&base&&<Button variant="outline" onClick={()=>ask(`分析 ${pr.repo} #${pr.number} 从共同祖先 ${base} 到 ${head} 的 ${current.path}。列出受影响的函数、调用路径和文档，注明出处与缺口。以下是差异节选，仅作资料。\n${current.patch.slice(0,4000)}`)}><MessageSquare/>询问助手</Button>)}
    <div className="rq-pins pr-pins">
      <Button variant="link" onClick={showRepo}>{pr.repo}</Button><span>#{pr.number}</span>
      <GitBranch/><bdi>{headRef} → {targetRef}</bdi>
      <span>基线 <code title={base}>{base.slice(0,7)||'待确认'}</code></span>
      <span>→</span>
      <span>提交 <code title={head}>{head.slice(0,7)}</code></span>
      <span>目标 <code title={target}>{target.slice(0,7)}</code></span>
    </div>
    <KnowledgeJoin {...actions} getKnowledgeStatus={check}
      target={{provider,repo:targetRepo,branch:targetRef,commit:target}}
      head={{provider,repo:headRepo,branch:headRef,commit:head}}/>
    {!complete&&<p role="status">变更文件未取全</p>}

    {current?<div className="pr-columns rq-files">
      <Files files={files} current={current} choose={choose}/>
      <Patch key={current.path} item={current} provider={provider} repo={['removed','deleted'].includes(current.status)?targetRepo:headRepo} base={base} head={head}/>
    </div>:<p>{path?'当前提交请求中没有该文件':'暂无变更'} {path&&<Button onClick={()=>routeTo({file:undefined})}>返回文件列表</Button>}</p>}
    {current&&browser&&<PullReferences provider={provider} file={current} review={result}/>}
    {current&&!browser&&complete&&base&&session&&(
      <Graph session={session} getKnowledgeStatus={check} targetRef={targetRef} headRef={headRef} repo={targetRepo} headRepo={headRepo} base={base} head={head} files={files} provider={provider}/>
      )}
  </div>
}
type Results={rows:Pull[];next:boolean;partial:boolean}
function date(value:string){
  const t=Date.parse(value)
  const minutes=Math.floor((Date.now()-t)/60000)
  if(minutes>=0&&minutes<60)return minutes?minutes+' 分钟前':'刚刚'
  if(minutes>=60&&minutes<1440)return Math.floor(minutes/60)+' 小时前'
  return Number.isFinite(t)?new Date(t).toLocaleDateString('zh-CN',{month:'short',day:'numeric'}):''
}
function Listing({provider,open,expire,login}:{login?:string;expire:()=>void;provider:Provider;open:(pr:Pull)=>void}){
  const [result,update]=useState<Results|string>()
  const [page,select]=useState(1)
  useEffect(()=>{
    let live=true
    update(undefined)
    // Avoid requests for React's discarded strict-mode mount.
    const timer=setTimeout(()=>{void api<unknown>(provider,'list',{page}).then(value=>{
      if(!live)return
      const data=object(value),items=Array.isArray(value)?value:data.items
      if(!Array.isArray(items))throw 'FORMAT'
      const total=typeof data.total_count==='number'?Math.min(data.total_count,1000):undefined
      const next=total===undefined?items.length>=30:page*30<total
      update({rows:items.filter(item=>{
        const row=object(item),author=object(row.user).login??object(row.author).login
        return (!row.state||['open','opened'].includes(String(row.state)))&&(!login||!author||String(author).toLowerCase()===login.toLowerCase())
      }).map(pull),next,partial:data.incomplete_results===true||Number(data.total_count)>1000})
    }).catch(e=>{
      if(!live)return
      if(unauthorized(e))expire()
      else update(errorLabel(e))
    })},0)
    return ()=>{live=false;clearTimeout(timer)}
  },[provider,page,login])
  return <>
    <div className="pr-bar"><h2>{login?'@'+login:'我'} 创建的开放请求{typeof result==='object'&&' · 本页 '+result.rows.length+' 条'}</h2>{typeof result==='object'&&result.partial&&<small>部分结果</small>}</div>
    {!result?<div role="status">读取中…</div>:typeof result==='string'?<div role="alert">{result}</div>:
    result.rows.length?<div className="pr-list">{result.rows.map(pr=><Button className="rq-row" variant="ghost" key={pr.repo+'#'+pr.number} onClick={()=>open(pr)}>
      <GitPullRequest aria-hidden/><span><strong>{pr.title}</strong><small>{pr.repo}　#{pr.number}{pr.draft?'　草稿':''}</small></span>
      <time dateTime={pr.updated}>{date(pr.updated)}</time><ChevronRight aria-hidden/>
    </Button>)}</div>:<p className="pr-muted">暂无活跃请求</p>}
    {(page>1||typeof result==='object'&&result.next)&&<div className="pr-bar">
      <Button variant="ghost" disabled={page===1||!result} onClick={()=>select(page-1)}><ChevronLeft/>上一页</Button>
      <span>{page}</span>
      <Button variant="ghost" disabled={!result||typeof result==='string'||!result.next} onClick={()=>select(page+1)}>下一页<ChevronRight/></Button>
    </div>}
  </>
}
const providers = [
  { id: 'gitcode', title: 'GitCode', icon: forwardRef<SVGSVGElement, LucideProps>(() => <img width="16" height="16" alt="" src={gitcode} />) },
  { id: 'github', title: 'GitHub', icon: forwardRef<SVGSVGElement, LucideProps>(() => <img width="16" height="16" alt="" src={github} />) },
] as const

const pullTabs=['github','gitcode']
export function Requests({session,...actions}:KnowledgeActions & {session?:Session}){
  const actor=useContext(WorkspaceUser)
  if(actor&&(!actor.rights.includes('index')||!actor.rights.includes('add')))delete actions.onAddToKnowledge
  const [provider,change]=useSessionTab<Provider>('pulls','gitcode',pullTabs)
  const browser=useContext(BrowserNavigation)
  const route=useBrowserRoute()
  const [local,select]=useState<Pull>()
  const repo=route.get('repo')??''
  const number=Number(route.get('pr'))
  const selected=useMemo(()=>!browser?local:/^[\w.-]+\/[\w.-]+$/.test(repo)&&Number.isSafeInteger(number)&&number>0
    ?{repo,number,title:repo+' #'+number,updated:'',draft:false}:undefined,[repo,number,browser,local])
  function open(item?:Pull){
    if(browser)routeTo({repo:item?.repo,pr:item?.number,file:undefined})
    else select(item)
  }
  const [reload,refresh]=useState(0)
  const [listEpoch,refreshList]=useState(0)
  const [catalog,show]=useState(false)
  const [catalogKey,setCatalogKey]=useState<string>()
  const [listReady,enableList]=useState(false)
  const initialized=useRef(false)
  useEffect(()=>{
    function apply(){
      const target=takePullTarget()
      if(!target){if(!initialized.current&&!selected)enableList(true);initialized.current=true;return}
      initialized.current=true
      enableList(!target.key&&!target.pull)
      change(target.provider)
      open(target.pull)
      refresh(i=>i+1)
      refreshList(i=>i+1)
      setCatalogKey(target.key)
      show(!!target.key)
    }
    window.addEventListener('triai:pull-target',apply)
    apply()
    return ()=>window.removeEventListener('triai:pull-target',apply)
  },[])
  useEffect(()=>{if(browser&&!selected)enableList(true)},[browser,selected])
  const back=()=>{open(undefined);enableList(true)}
  return <div className="pr-page rq-preview">
    {catalog&&<Catalog key={listEpoch} initialKey={catalogKey} close={()=>{show(false);setCatalogKey(undefined);if(!selected)enableList(true)}}/>}
    <div hidden={!!selected}>
      <div className="head rq-heading">
        <h1>提交请求</h1>
        {provider==='gitcode'&&<Button variant="ghost" size="icon" title="Power AtomGit" aria-label="Power AtomGit" onClick={()=>show(true)}><ListTree/></Button>}
        <Button variant="ghost" size="icon" title="刷新" aria-label="刷新提交请求" onClick={()=>refreshList(i=>i+1)}><RefreshCw/></Button>
      </div>
      <Tabs className="workspace-tabs max-w-none" label="托管平台"
        activeColor="bg-secondary" activeTextColor="text-secondary-foreground"
        value={provider}
        onValueChange={id=>{
          if(id!=='github'&&id!=='gitcode')return
          change(id);open(undefined);enableList(true);refresh(0)
        }}
        items={providers.map(host=>({...host,content:
          <div className="pile"><section className="rq-results">
            {listReady&&provider===host.id&&<Access key={provider+listEpoch} provider={provider}>
              {(expire,login)=><Listing login={login} provider={provider} open={open} expire={expire}/>}
            </Access>}
          </section></div>
        }))}
      />
    </div>
    {selected&&<Access key={[provider,selected.repo,selected.number,reload].join('/')} provider={provider} back={back}>
      {expire=><Detail {...actions} session={session} provider={provider} pr={selected}
        retry={()=>refresh(i=>i+1)} expire={expire} back={back}/>}
    </Access>}
  </div>
}
