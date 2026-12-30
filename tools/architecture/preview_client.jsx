// Virtual Vite entry rooted at apps/desktop/src. Loaded only in the single-file design preview.
import {createRoot} from 'react-dom/client'
import {useState,useEffect,useRef} from 'react'
import {ArrowLeft,ArrowRightLeft,Maximize2,Minimize2,Minus,Plus,Scan,X} from 'lucide-react'
import {stackLevel} from './pages/architecture/stackModel'
import {ComponentStack} from './pages/architecture/ComponentStack'

const {css,entries,groups}=JSON.parse(document.getElementById('triai-repos').textContent)
const records=new Map(entries.map(r=>[r.repo,r]))
const base=`
:host{display:block;color:#232e41;--bg:#fff;--line:#dfe5ed;--sub:#f5f8fc;--accent:#3367c8;--ink:#232e41;--muted:#697789;font:14px/1.45 system-ui;letter-spacing:0;text-align:left}
*{box-sizing:border-box}button,select,input{font:inherit;color:inherit}
button,select{background:none;border:0;cursor:pointer;display:inline-flex;align-items:center;justify-content:center;gap:6px;padding:4px 8px;min-height:30px;border-radius:6px;font-size:13px}
button svg{width:16px;height:16px;flex:none}button:hover,select:hover{background:var(--sub)}
.shell{border:1px solid var(--line);border-radius:12px;overflow:hidden;display:flex;flex-direction:column;height:clamp(490px,calc(100dvh - 252px),1020px);position:relative;background:radial-gradient(#dfe6ef .75px,transparent 1px) 0 0/18px 18px,#fafbfd}
:host(:fullscreen) .shell,:host([solo]) .shell{height:100dvh;border-radius:0;border:0}
iframe{border:0;flex:1;width:100%;min-height:0}
.controls,.ctrl{position:absolute;display:flex;align-items:center;gap:2px;padding:3px;background:var(--bg);border:1px solid var(--line);border-radius:9px;box-shadow:0 2px 8px #263d590b;z-index:1}
.controls{top:14px;right:14px}.ctrl{bottom:14px;left:14px}.groups{overflow:auto;flex:1;margin:62px 0;padding:0 14px}
.groups>div{columns:280px;column-gap:14px}.groups section{break-inside:avoid;background:white;border:1px solid var(--line);border-radius:10px;padding:10px;margin-bottom:14px}
.groups b{display:block;padding:5px 7px;color:var(--accent)}.groups section div{display:flex}.groups section button:first-child{justify-content:start;overflow-wrap:anywhere;text-align:left;flex:1}
.repo-header{display:flex;align-items:center;gap:8px;background:white;border-bottom:1px solid var(--line);padding:8px 12px}
.repo-header select{max-width:48%;background:var(--sub)}.repo-header button:last-child{margin-left:auto}
.standalone .repo-header{position:absolute;right:16px;top:16px;z-index:2;border:1px solid var(--line);border-radius:9px;padding:3px}.standalone .cs-sheet header{padding-right:88px}
.reader{overflow:auto;min-height:0;flex:1;background:white}
dialog{border:1px solid var(--line);border-radius:13px;width:min(680px,90vw);box-shadow:0 10px 40px #0f172a24;color:var(--ink);overflow-wrap:anywhere}
dialog::backdrop{background:#1c304938}dialog button{float:right}dialog pre{padding:14px;white-space:pre-wrap;background:#f5f8fc;font:13px/1.6 monospace;border-radius:7px}
dialog a{color:var(--accent)}
@media(max-width:520px){.controls{right:8px}.controls button{padding:4px 5px}}
`

function Frame(){
  const ref=useRef(null)
  useEffect(()=>{
    const html=JSON.parse(document.getElementById('triai-map').textContent)
    const url=URL.createObjectURL(new Blob([html],{type:'text/html;charset=utf-8'}))
    ref.current.src=url
    return ()=>URL.revokeObjectURL(url)
  },[])
  return <iframe title="仓库地图" ref={ref}/>
}

function Groups({open}){
  const [zoom,setZoom]=useState(100)
  const [hidden,setHidden]=useState([])
  return <>
    <div className="groups"><div style={{zoom:zoom/100}}>
      {groups.map(group=>{
        const names=group.names.filter(name=>!hidden.includes(name))
        return names.length>0&&<section key={group.label}><b>{group.label} · {names.length}</b>
          {names.map(name=><div key={name}>
            <button title={name} onClick={()=>open(name)}>{name}</button>
            <button aria-label={'隐藏 '+name} onClick={()=>setHidden([...hidden,name])}><Minus/></button>
          </div>)}
        </section>
      })}
    </div></div>
    <div className="ctrl">
      <button data-act="out" aria-label="缩小" onClick={()=>setZoom(Math.max(50,zoom-10))}><Minus/></button>
      <span>{zoom}%</span>
      <button data-act="in" aria-label="放大" onClick={()=>setZoom(Math.min(200,zoom+10))}><Plus/></button>
      <button data-act="fit" aria-label="适配" onClick={()=>setZoom(100)}><Scan/></button>
    </div>
  </>
}

function Excerpt({source,dismiss}){
  const dialog=useRef(null)
  useEffect(()=>{dialog.current.showModal()},[])
  const {repo,path,commit,line,text}=source
  const remote=records.get(repo)?.web
  const link=remote?.startsWith('https://')&&/^[0-9a-f]{40,64}$/.test(commit)
    ? remote.replace(/\.git$/,'')+'/blob/'+commit+'/'+path.split('/').map(encodeURIComponent).join('/')+(line?'#L'+line:''):null
  return <dialog ref={dialog} onClose={dismiss}>
    <button aria-label="关闭" onClick={()=>dialog.current.close()}><X/></button>
    <strong>{repo} / {path}{line?' · L'+line:''}</strong>
    <div>{commit}</div>
    {source.label&&<p>{source.label}</p>}
    {text&&<pre>{text}</pre>}
    {link&&<a href={link} target="_blank" rel="noopener noreferrer">打开源码 ↗</a>}
  </dialog>
}

function Repository({repo}){
  const [model,setModel]=useState()
  const [source,show]=useState()
  useEffect(()=>{
    let current=true
    async function decode(){
      const entry=records.get(repo)
      if(!entry)return null
      const bytes=Uint8Array.fromBase64?Uint8Array.fromBase64(entry.payload):Uint8Array.from(atob(entry.payload),c=>c.charCodeAt(0))
      const stream=new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))
      const value=await new Response(stream).json()
      const h=value.hierarchy
      if(!h)return value
      return stackLevel({...value,hierarchy:{...h,nodes:new Map(h.nodes),shared:new Map(h.shared)}})
    }
    decode().then(value=>{if(current)setModel(value)}).catch(()=>{if(current)setModel(null)})
    return ()=>{current=false}
  },[repo])
  return <div className="reader">
    {model?<ComponentStack model={model} onOpen={show}
      onFile={records.get(repo)?.web?.startsWith('https://')?path=>show({repo,commit:model.commit,path}):undefined}/>:<p role="status">{model===null?'此仓库没有可读取的架构记录。':'正在读取仓库结构…'}</p>}
    {source&&<Excerpt source={source} dismiss={()=>show(null)}/>}
  </div>
}

function Preview({host,name}){
  const [repo,setRepo]=useState(name)
  const [groups,setGroups]=useState(false)
  const [full,setFull]=useState(document.fullscreenElement===host)
  useEffect(()=>{
    const update=()=>setFull(document.fullscreenElement===host)
    document.addEventListener('fullscreenchange',update)
    return ()=>document.removeEventListener('fullscreenchange',update)
  },[host])
  const expand=<button data-atlas="full" onClick={()=>full?document.exitFullscreen():host.requestFullscreen()}>
    {full?<><Minimize2/>退出全屏</>:<><Maximize2/>全屏</>}
  </button>
  return <>
    <style>{base+css}</style>
    <div className={name?"shell standalone":"shell"}>
      {repo?<><div className="repo-header">
        {!name&&<><button data-act="back" onClick={()=>setRepo('')}><ArrowLeft/>全部仓库</button>
        <select aria-label="选择仓库" value={repo} onChange={e=>setRepo(e.target.value)}>
          {!records.has(repo)&&<option disabled value={repo}>{repo}</option>}
          {entries.map(r=><option key={r.repo}>{r.repo}</option>)}
        </select></>}{expand}
      </div><Repository key={repo} repo={repo}/></>:<>
        <div className="controls tools">
          <button data-atlas="switch" onClick={()=>setGroups(!groups)}><ArrowRightLeft/>切换视图</button>{expand}
        </div>
        {groups?<Groups open={setRepo}/>:<Frame/>}
      </>}
    </div>
  </>
}

class MapPreview extends HTMLElement{
  static get observedAttributes(){return ['name']}
  connectedCallback(){
    if(!this.shadowRoot)this.attachShadow({mode:'open'})
    this.app??=createRoot(this.shadowRoot)
    this.attributeChangedCallback()
  }
  attributeChangedCallback(){
    const name=this.getAttribute('name')||''
    this.app?.render(<Preview host={this} name={name} key={name}/>)
  }
  disconnectedCallback(){
    queueMicrotask(()=>{if(!this.isConnected){this.app?.unmount();this.app=null}})
  }
}
customElements.define('triai-architecture',MapPreview)
