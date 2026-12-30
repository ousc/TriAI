import {organizations,connectivity} from '../../apps/desktop/src/pages/repositories/atlas/organizations.mjs'
// node tools/architecture/zoom.mjs INPUT.json OUTPUT.html
// Pass optional JSON relation arrays after OUTPUT. TRIAI_EMBED=1 updates the
// existing client preview in place. Use the desktop component for single repositories.
import {readFileSync,writeFileSync,renameSync} from 'node:fs'
import {resolve} from 'node:path'
import {gzipSync,gunzipSync} from 'node:zlib'
import {createHash} from 'node:crypto'

const [source,out,...layers]=process.argv.slice(2)
if(!source||!out||resolve(source)===resolve(out))throw Error('node tools/architecture/zoom.mjs INPUT.json OUTPUT.html')
// A complete atlas can exceed the JS string limit even when every field
// is individually readable. Split at root-object commas in the UTF-8 bytes;
// never split quotes, escaped delimiters, nested collections or characters.
function parseSnapshot(bytes){
  if(bytes.length<256*1024*1024)return JSON.parse(bytes.toString('utf8'))
  const result=Object.create(null)
  let start=0,depth=0,quoted=false
  for(let i=0;i<bytes.length;i++){
    const c=bytes[i]
    if(quoted){
      if(c===92)i++
      else if(c===34)quoted=false
      continue
    }
    if(c===34)quoted=true
    else if(c===123||c===91){
      if(depth===0){
        if(c!==123||bytes.toString('utf8',0,i).trim())throw Error('Expected an atlas object')
        start=i+1
      }
      depth++
    }else if(depth===1&&(c===44||c===125)){
      const field=JSON.parse('{'+bytes.toString('utf8',start,i)+'}')
      if(Object.keys(field).length!==1)throw Error('Expected a snapshot field')
      Object.assign(result,field)
      if(c===125){
        if(bytes.toString('utf8',i+1).trim())throw Error('Trailing snapshot data')
        return result
      }
      start=i+1
    }else if(c===125||c===93)depth--
  }
  throw Error('Incomplete atlas')
}
const data=parseSnapshot(source.endsWith('.atlas.gz')?gunzipSync(readFileSync(source)):readFileSync(source))
for(const file of layers){
  for(const e of JSON.parse(readFileSync(file,'utf8'))){
    if(!['call','interface','docs','doccode','gn-external'].includes(e.kind)||!['candidate','verified'].includes(e.status)||
       ![e.sourceCommit,e.targetCommit].every(id=>/^[a-f0-9]{40}$/.test(id))||!e.text?.trim()||!e.targetText?.trim())throw Error('Incomplete evidence')
    data.links.push({...e,count:1})
  }
}
if(process.env.TRIAI_SOURCES)data.texts=JSON.parse(readFileSync(process.env.TRIAI_SOURCES,'utf8'))
const byName=new Map()
for(const r of data.repositories){
  if(typeof r.repo!=='string'||!r.repo||typeof r.commit!=='string'||!r.commit||byName.has(r.repo)||
    !Array.isArray(r.files)||r.files.some(f=>typeof f!=='string'||!f))throw Error('Invalid repository or file')
  r.files.sort()
  byName.set(r.repo,new Set(r.files))
}
if(!byName.size||!data.release)throw Error('Expected a release and repository pins')
for(const e of data.links){
  if(e.status!=null&&!['candidate','verified'].includes(e.status)||!byName.get(e.source)?.has(e.from)||!byName.get(e.target)?.has(e.to)||
     ![e.count,e.line,e.endLine].every(v=>Number.isSafeInteger(v)&&v>=1)||!e.kind)throw Error('Invalid link '+JSON.stringify(e).slice(0,500))
}
import {citationBundle} from './citation_bundle.mjs'
const script=await citationBundle()+';'+organizations.toString()+';'+connectivity.toString()+';('+viewer.toString()+')()'
const hash=createHash('sha256').update(script).digest('base64')
// Keep large component facts out of the map frame. The single-repository
// views consume them once through the production stack projection below.
const {architecture,hierarchy,...map}=data
const html=`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'sha256-${hash}'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>TriAI · 仓库地图</title>
<style>
*{box-sizing:border-box}body{font:13px/1.5 -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif;color:#243347;margin:0;overflow:hidden;background:#fbfcfd}
#map{display:block;width:100vw;height:100dvh;cursor:grab;touch-action:none;outline:none;background:radial-gradient(circle,#e3e8ee .8px,transparent 1px) 0 0/17px 17px}
header,footer,nav,.row{display:flex;align-items:center;gap:8px}
header,footer{position:absolute;left:22px;right:22px;justify-content:space-between;pointer-events:none}header{top:18px}footer{bottom:18px}
nav,#search,#results,aside,#tip{background:#fffffff7;border:1px solid #e3e8ef;border-radius:14px;box-shadow:0 3px 14px #52657d0c,0 1px 3px #52657d09;pointer-events:auto}
nav,#search{height:44px;padding:5px;gap:3px}
button,input{font:inherit;color:inherit;background:none;border:0}button{border-radius:9px;cursor:pointer;padding:6px 10px;white-space:nowrap;display:flex;align-items:center;justify-content:center;gap:5px;min-height:32px}
button:hover,button:focus-visible{background:#eff4fa}button:disabled{opacity:.35;cursor:default}button[aria-pressed=true]{background:#eaf1fa;color:#245995}
svg{width:17px;height:17px;fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round}
#search{width:280px;display:flex;align-items:center;position:relative;padding:0 12px;color:#596c81}input{min-width:0;width:100%;outline:0;padding:6px}#search:focus-within{border-color:#98b8d9}
#results{position:absolute;right:0;top:50px;padding:6px;width:min(430px,90vw);max-height:57vh;overflow:auto}
#results button{display:block;text-align:left;white-space:normal;overflow-wrap:anywhere;width:100%}
#tip{position:absolute;pointer-events:none;padding:10px 14px;max-width:min(430px,90vw);overflow-wrap:anywhere}
#hint{font-size:12px;color:#6b7a8c;background:#fbfcfde8;padding:5px 8px;border-radius:8px}
#zoom{min-width:60px;font-variant-numeric:tabular-nums;color:#516378;text-align:center}
aside{position:absolute;top:76px;right:22px;width:min(354px,90vw);padding:15px;max-height:calc(100dvh - 150px);overflow:auto;overflow-wrap:anywhere}
aside .row{justify-content:space-between}strong{font-size:14px}small{display:block;color:#6a788b;font-size:12px;margin:3px 0}
article{padding:11px 0;border-top:1px solid #e6ebf0;margin-top:10px}article button{white-space:normal;overflow-wrap:anywhere;text-align:left;justify-content:flex-start;color:#285992;padding:4px;width:100%;display:block}
#loading{position:absolute;inset:40% 15%;text-align:center;color:#5f7084}
[hidden]{display:none!important}@media(max-width:720px){header,footer{left:9px;right:9px}#hint{display:none}#search input{font-size:12px}aside{right:10px}}
header{justify-content:flex-start;right:${process.env.TRIAI_EMBED==='1'?219:22}px}
#search{width:min(280px,100%)}
#results{left:0;right:auto}
footer{left:14px;bottom:14px;justify-content:flex-start}
nav{height:38px;border-radius:9px;padding:3px;gap:1px}
nav button{padding:4px;min-width:31px;min-height:30px}
#zoom{min-width:43px;font-size:12px}
#fit{margin-left:5px}
aside{background:white;width:min(400px,92vw);bottom:124px;max-height:fit-content}
:root{--ink:#253446;--gold:#245995;--hover:#d7e8ff;--panel:white;--line:#dbe4ef}
article .document-chip{display:inline-flex;width:auto;max-width:100%;padding:2px 8px;margin:2px 3px;background:#edf3fa;font-size:12px;min-height:23px;vertical-align:middle;line-height:1.45}
.document-chip svg{width:12px;height:12px;flex:none}
article:has(.document-chip:is(:hover,:focus)) .quote{background:#fff4cf}
.quote{line-height:1.8;white-space:pre-wrap;overflow-wrap:anywhere}
.quote.code{font:12px/1.7 ui-monospace,monospace}
[role=tooltip]{pointer-events:none;max-height:38vh!important;position:fixed;z-index:50;border-radius:12px;padding:12px;box-shadow:0 6px 28px #37537820;overflow:auto;white-space:pre-wrap}
@media(max-width:520px){header{left:8px;top:13px;right:205px}#search{padding:0 6px;height:38px}}
#detail.reader{width:min(740px,90vw);bottom:122px;max-height:none}
#detail>.row:first-child{position:sticky;top:-15px;z-index:3;background:white;padding:4px 0}
#detail .document-chip{display:inline-flex;padding:2px 7px;background:#eef4ff;min-height:21px;line-height:1.45;font:12px system-ui;vertical-align:middle;max-width:100%}
.source-file{font:12px/1.8 ui-monospace,Menlo,monospace;white-space:pre-wrap;overflow-wrap:anywhere;margin:12px 0}
.source-file.prose{font:14px/1.85 system-ui}
.source-file>[data-line]{padding:0 8px 0 54px;position:relative}
.source-file>[data-line]::before{content:attr(data-line);position:absolute;left:0;width:42px;text-align:right;font:11px/22px monospace;color:#8594aa}
.source-file>[data-line]:has(.document-chip){background:#f5f8fd}
.source-file>[data-line]:has(.document-chip:is(:hover,:focus)){background:#fff5cf}
#detail article .row button{width:auto;white-space:nowrap}
@media(max-width:960px){#detail.reader{bottom:154px}}
</style></head><body>
<canvas id="map" tabindex="0" aria-label="仓库地图。方向键平移，加减键缩放，回车展开中心区域，Esc 返回。"></canvas>
<header><div id="search"><svg viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m16 16 5 5"/></svg><input id="query" type="search" aria-label="搜索仓库、目录或文件" placeholder="搜索仓库、目录或文件"><div id="results" hidden></div></div></header>
<footer>
<nav><button id="minus" aria-label="缩小">−</button><span id="zoom">100%</span><button id="plus" aria-label="放大">＋</button><button id="fit" title="适配" aria-label="适配"><svg viewBox="0 0 24 24"><path d="M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6"/></svg></button></nav></footer>
<aside id="detail" hidden></aside><div id="tip" hidden></div><div id="loading">正在载入仓库地图…</div>
<script type="application/octet-stream" id="data">${gzipSync(JSON.stringify(map)).toString('base64')}</script>
<script>${script}</script></body></html>`
if(process.env.TRIAI_EMBED==='1'){
  const client=readFileSync(out,'utf8')
  const {embedPreview}=await import('./stack_preview.mjs')
  let next=await embedPreview(client,html,data)
  // Preserve storage identifiers and the repository import/export format.
  next=next.replace('<title>triAI ·','<title>TriAI ·')
    .replaceAll('`triAI`','`TriAI`')
  writeFileSync(out+'.atlas-tmp',next,{flag:'wx'})
  renameSync(out+'.atlas-tmp',out)
}else writeFileSync(out,html)
console.log(out,data.repositories.length,'repositories',data.links.length,'links')

async function viewer(){
  'use strict'
  const $=id=>document.getElementById(id)
  const canvas=$('map'),ctx=canvas.getContext('2d')
  let snapshot
  try{
    const payload=$('data').textContent
    $('data').remove()
    const gz=Uint8Array.fromBase64?Uint8Array.fromBase64(payload):Uint8Array.from(atob(payload),c=>c.charCodeAt(0))
    snapshot=await new Response(new Blob([gz]).stream().pipeThrough(new DecompressionStream('gzip'))).json()
  }catch{ $('loading').textContent='无法解压快照，请使用新版浏览器。';return }
  const {repositories,links:all}=snapshot
  const labelsByKind={'gn-external':'构建依赖',call:'跨仓调用',interface:'接口',docs:'文档之间',doccode:'文档与代码'}
  const verified=all.filter(e=>e.status!=='candidate').sort((a,b)=>Number(!a.status)-Number(!b.status))
  const historical=e=>e.sourceCommit&&(e.sourceCommit!==pins.get(e.source).commit||e.targetCommit!==pins.get(e.target).commit)
  let links=all,kind='',touched=new Set()

  const pins=new Map(repositories.map(r=>[r.repo,r]))
  const colors=[[50,112,166],[35,130,116],[132,99,170],[175,108,57],[79,133,72],[171,86,117],[65,131,150],[104,112,167]]
  const clamp=(n,a,b)=>Math.max(a,Math.min(b,n))
  const rgb=(c,a=1)=>'rgba('+c.join(',')+','+a+')'
  const tone=(c,a)=>rgb(c.map(v=>Math.round(255+(v-255)*a)))
  const byRepo=new Map()
  function make(parent,name,type,n){
    return {name,type,parent,n,weight:1+Math.log2(1+n)**.8,color:parent?.color,repo:parent?.repo,path:'',children:null}
  }
  const root=make(null,'仓库地图','root',repositories.reduce((s,r)=>s+r.files.length,0))
  root.children=connectivity(organizations(repositories),all).map(({label,names,sections},i)=>{
    const g=make(root,label,'group',names.reduce((n,r)=>n+pins.get(r).files.length,0))
    g.color=colors[i%colors.length]
    g.sections=sections
    g.children=names.map(name=>{
      const r=make(g,name,'repo',pins.get(name).files.length)
      r.repo=name
      byRepo.set(name,r)
      return r
    })
    g.weight=3+Math.sqrt(names.length)*3
    return g
  })
  // Sorted ranges are local to each repository. Directory expansion never
  // allocates a node for every file in the snapshot.
  const children=n=>{
    if(!n.children){
      const files=pins.get(n.repo).files
      const groups=new Map()
      for(let i=n.lo??0;i<(n.hi??files.length);i++){
        const path=files[i],part=path.slice(n.path.length),slash=part.indexOf('/')
        const name=slash<0?part:part.slice(0,slash+1)
        let item=groups.get(name)
        if(!item){
          item=make(n,name,slash<0?'file':'dir',0)
          item.path=n.path+name;item.lo=i
          groups.set(name,item)
        }
        item.hi=i+1;item.n++
      }
      n.children=[...groups.values()]
      for(const item of n.children)item.weight=1+Math.log2(1+item.n)
    }
    if(!n.ready&&n.children.length){
      n.children.sort((a,b)=>b.weight-a.weight||a.name.localeCompare(b.name))
      const pad=n.type==='root'?0:.014*Math.min(n.w,n.h)
      const header=n.type==='root'?0:Math.min(n.h*.085,n.w*.08)
      if(n.sections){
        const slots=new Map()
        n.sections.forEach((band,i)=>band.names.forEach(name=>slots.set(name,i)))
        n.children.sort((a,b)=>slots.get(a.name)-slots.get(b.name))
      }
      const sum=[0]
      for(const c of n.children)sum.push(sum.at(-1)+c.weight)
      function cut(l,r,x,y,w,h){
        if(r-l===1){
          const child=n.children[l],gap=n===root?11:Math.min(.028*Math.min(w,h),.009*Math.min(n.w,n.h))
          if(n===root)child.cell={x,y,w,h}
          Object.assign(child,{x:x+gap,y:y+gap,w:w-2*gap,h:h-2*gap})
          return
        }
        const total=sum[r]-sum[l]
        let split=l+1
        while(split<r-1&&Math.abs(sum[split]-sum[l]-total/2)>Math.abs(sum[split+1]-sum[l]-total/2))split++
        const f=(sum[split]-sum[l])/total
        if(w>=h){
          cut(l,split,x,y,w*f,h)
          cut(split,r,x+w*f,y,w*(1-f),h)
        }else{
          cut(l,split,x,y,w,h*f)
          cut(split,r,x,y+h*f,w,h*(1-f))
        }
      }
      const top=n.y+pad+header,height=n.h-2*pad-header
      if(n.sections&&n.children.length>1){
        let start=0,y=top
        const gap=Math.min(12,height*.1/n.sections.length)
        const remaining=height-gap*(n.sections.length-1)
        const weight=n.sections.reduce((a,b)=>a+b.names.length**.8,0)
        for(const section of n.sections){
          const end=start+section.names.length,h=remaining*section.names.length**.8/weight
          cut(start,end,n.x+pad,y,n.w-2*pad,h)
          start=end;y+=h+gap
        }
      }else cut(0,n.children.length,n.x+pad,top,n.w-2*pad,height)
      n.lookup=new Map(n.children.map(c=>[c.name,c]))
      n.ready=true
    }
    return n.children
  }
  Object.assign(root,{x:0,y:0,w:1380,h:790})
  for(const g of root.children){
    const peers=root.children.filter(c=>c.name===g.name)
    if(peers.length>1)peers.forEach((c,i)=>c.name+=' · '+(i+1))
  }
  children(root)
  function next(n,path){
    children(n)
    const part=path.slice(n.path.length),slash=part.indexOf('/')
    return n.lookup?.get(slash<0?part:part.slice(0,slash+1))
  }
  function locate(repo,path){
    let n=byRepo.get(repo)
    children(n.parent)
    while(n&&n.path!==path)n=next(n,path)
    return n
  }
  const reduced=matchMedia('(prefers-reduced-motion: reduce)').matches
  const fmt=n=>n.toLocaleString('zh-CN')

  const names={repo:'仓库',dir:'目录',file:'文件',group:'仓库组'}
  const title=n=>n.type==='group'?n.name+' · '+n.children.length+' 仓':n.type==='repo'?n.repo:n.repo+' / '+n.path
  const hierarchy=n=>n.type==='group'||n.type==='repo'?title(n):n.name
  const rect=(x,y,w,h,r,fill,stroke,line=1)=>{
    ctx.beginPath();ctx.roundRect(x,y,w,h,Math.max(0,Math.min(r,w/2,h/2)))
    if(fill){ctx.fillStyle=fill;ctx.fill()}
    if(stroke){ctx.strokeStyle=stroke;ctx.lineWidth=line;ctx.stroke()}
  }
  function text(value,x,y,width,size=13,weight=500,color='#33455b'){
    if(width<16)return
    ctx.font=weight+' '+size+'px -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif'
    ctx.fillStyle=color
    if(ctx.measureText(value).width>width){
      let l=0,h=value.length
      while(h-l>1){
        const m=(h+l)>>1
        if(ctx.measureText(value.slice(0,m)+'…').width<=width)l=m
        else h=m
      }
      value=value.slice(0,l)+'…'
    }
    ctx.fillText(value,x,y)
  }
  let W,H,base,cam,goal,active=0,selected,hover,drag,visible=[],routes=[],detailNode
  const history=[]
  const center=()=>({x:root.w/2,y:root.h/2,s:base})
  const screen=n=>({x:(n.x-cam.x)*cam.s+W/2,y:(n.y-cam.y)*cam.s+H/2,w:n.w*cam.s,h:n.h*cam.s})
  function frame(){
    active=0
    const more=Math.abs(goal.x-cam.x)*goal.s+Math.abs(goal.y-cam.y)*goal.s+Math.abs(goal.s-cam.s)/goal.s*100>.2
    if(more&&!reduced){
      clearHint()
      const s=cam.s*(goal.s/cam.s)**.24
      const t=.24*goal.s/s
      cam={x:cam.x+(goal.x-cam.x)*Math.min(.6,t),y:cam.y+(goal.y-cam.y)*Math.min(.6,t),s}
      active=requestAnimationFrame(frame)
    }else cam={...goal}
    draw()
  }
  function refresh(){if(!active)active=requestAnimationFrame(frame)}
  function resize(){
    W=innerWidth;H=innerHeight
    const dpr=Math.min(2,devicePixelRatio||1)
    canvas.width=W*dpr;canvas.height=H*dpr;ctx.setTransform(dpr,0,0,dpr,0,0)
    const old=base
    base=Math.max(.01,Math.min((W-44)/root.w,(H-144)/root.h))
    if(!cam)cam=goal=center()
    else goal={...goal,s:goal.s*base/old}
    refresh()
  }
  const contains=(b,x,y)=>x>=b.x&&x<b.x+b.w&&y>=b.y&&y<b.y+b.h
  let serial=0
  function draw(){
    serial++
    visible=[];routes=[]
    ctx.clearRect(0,0,W,H)
    const labels=[]
    function tile(n){
      const b=screen(n),{x,y,w,h}=b
      if(x>W||x+w<0||y>H||y+h<0||Math.min(w,h)<.35)return
      const group=n.type==='group',repo=n.type==='repo',file=n.type==='file'
      const emphasis=hover===n||selected===n
      const min=Math.min(w,h)
      const threshold=group?380:repo?320:250
      const reveal=file?0:clamp((Math.sqrt(w*h)-threshold)/100,0,1)*clamp((min-165)/70,0,1)*
        (group?clamp((cam.s/base-1.05)*4,0,1):1)
      const opened=reveal>0&&children(n).length
      const expanded=opened&&reveal>.5
      n.frame=serial;n.open=expanded;n.box=b
      visible.push(n)
      const line=emphasis?rgb(n.color):tone(n.color,group?.38:.26)
      rect(x,y,w,h,Math.min(group?18:10,min*.085),tone(n.color,expanded?.045:file?.045:group?.105:.09),min>6?line:null,emphasis?2:1)
      if(opened){
        const a=ctx.globalAlpha
        ctx.globalAlpha*=reveal
        for(const c of n.children)tile(c)
        ctx.globalAlpha=a
      }
      if(w<38||h<19)return
      const margin=clamp(min*.085,6,24)
      if(expanded){
        const bar=Math.min(h*.085,w*.08)
        if(bar>=15&&y>-bar)labels.push(()=>text(hierarchy(n),x+margin,y+Math.min(26,bar*.72),w-2*margin,clamp(bar*.56,11,16),600,rgb(n.color)))
      }else labels.push(()=>{
        const a=ctx.globalAlpha
        ctx.globalAlpha*=1-reveal
        const size=clamp(Math.min(w/15,min/6),11,group?22:17)
        const full=hierarchy(n)
        
        const tall=group&&h>152&&w>160
        const left=x+margin,space=w-2*margin
        if(tall){
          text(n.children.length+' 个仓库  ·  '+fmt(n.n)+' 个文件',left,y+margin+12,space,12,500,rgb(n.color))
          const font=clamp(space/(n.name.length*.62),12,19)
          ctx.font='650 '+font+'px -apple-system,BlinkMacSystemFont,sans-serif'
          const wrap=ctx.measureText(n.name).width>space&&n.name.includes(' · ')
          if(wrap){
            const parts=n.name.split(' · '),end=parts.pop()
            text(parts.join(' · '),left,y+margin+34,space,12,650,'#1c3046')
            text(end,left,y+margin+49,space,12,650,'#1c3046')
          }else text(n.name,left,y+margin+38,space,font,650,'#1c3046')
          const parts=children(n)
          const skip=wrap?62:50,start=y+margin+skip,inner=h-margin*2-skip
          for(const c of parts){
            const cx=left+(c.x-n.x)/n.w*space,cy=start+((c.y-n.y)/n.h-.085)/.915*inner
            const cw=space*c.w/n.w,ch=inner*c.h/n.h/.915
            const label=c.name.startsWith(n.name+'_')?c.name.slice(n.name.length+1):c.name
            const marked=kind&&touched.has(c)
            rect(cx+1,cy+1,cw-2,ch-2,6,rgb(n.color,marked?.24:.07+Math.log2(1+c.n)/135),marked?rgb(n.color,.82):rgb(n.color,.11))
            if(cw>32&&ch>19){
              const short=label.split(/[_-]/).filter(Boolean)
              let list=[],value=''
              ctx.font='500 11px -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif'
              for(const s of short){
                if(value&&ctx.measureText(value+'_'+s).width>cw-13){list.push(value);value=s}
                else value=value?value+'_'+s:s
              }
              list.push(value)
              const capacity=Math.max(1,Math.floor((ch-5)/13))
              if(list.length>capacity)list=capacity===1?[list.at(-1)]:[list[0]+'…',...list.slice(1-capacity)]
              list.forEach((l,i)=>text(l,cx+6,cy+ch/2+4+(i-(list.length-1)/2)*13,cw-10,11,500,'#405367'))
            }
          }
        }else if(file&&w>155&&h>96){
          const pin=pins.get(n.repo)
          const extension=n.name.includes('.')?n.name.split('.').at(-1).toUpperCase():'文件'
          const bounded=selected===n?clamp(y+margin,90,H-145):y+margin
          text(extension+'  ·  '+(n.path.slice(0,-n.name.length)||n.repo),left,bounded+10,space,11,500,rgb(n.color))
          text(n.name,left,bounded+35,space,16,640)
          const sample=pin.preview?.[n.path]
          const rows=sample?.lines||links.filter(e=>matches(n,e)).map(e=>e.source===n.repo?e.text:e.targetText).filter(Boolean)
          const max=Math.max(0,Math.floor((h-margin*2-46)/17))
          if(max>0){
            const off=Math.max(0,Math.floor((rows.length-max)/2))
            ctx.save()
            ctx.beginPath();ctx.rect(left,bounded+42,space,h-margin*2-42);ctx.clip()
            ctx.font='12px ui-monospace,Menlo,monospace';ctx.fillStyle='#42566e'
            rows.slice(off,off+max).forEach((r,i)=>ctx.fillText((sample?String(sample.line+off+i).padStart(3)+'   ':'')+r,left,bounded+59+i*17))
            ctx.restore()
          }
        }else{
          const info=!file&&h>65&&w>100
          text(full,left,y+h/2+(info?-3:size*.34),space,size,600)
          if(info)text(fmt(n.n)+' 个文件',left,y+h/2+18,space,12,400,rgb(n.color))
        }
        ctx.globalAlpha=a
      })
    }
    for(const n of root.children)tile(n)
    if(kind)for(const n of visible){
      if(!n.open&&n.box.w>22&&n.box.h>20){
        const {x,y,w,h}=n.box
        if(!touched.has(n))labels.push(()=>rect(x,y,w,h,Math.min(12,h/6,w/6),'#fbfcfdb3'))
        else labels.push(()=>rect(x,y,w,h,Math.min(12,h/6,w/6),null,'#3672b6',1.7))
      }
    }
    drawEdges()
    for(const draw of labels)draw()
    $('zoom').textContent=fmt(Math.round(cam.s/base*100))+'%'
  }
  function belongs(n,repo,path){
    return n.type==='group'?byRepo.get(repo).parent===n:n.repo===repo&&(n.type==='file'?path===n.path:path.startsWith(n.path))
  }
  function matches(n,e){return belongs(n,e.source,e.from)||belongs(n,e.target,e.to)}
  function endpoint(repo,path){
    let n=byRepo.get(repo).parent
    while(n.frame===serial&&n.open){
      const child=n.type==='group'?byRepo.get(repo):next(n,path)
      if(!child)break
      n=child
    }
    return n
  }
  // Route edges along empty gutters of the actual tree partition.
  const roads=new Map(),lanes=[]
  function point(x,y){
    const id=Math.round(x*100)+'/'+Math.round(y*100)
    if(!roads.has(id))roads.set(id,{x,y,near:new Set()})
    return roads.get(id)
  }
  for(const n of root.children){
    const {x,y,w,h}=n.cell
    n.ports=[]
    for(const t of [0,1]){
      point(x+w*t,y);point(x+w*t,y+h)
      n.ports.push([point(x+w*t,y+h/2),{x:x+w*t+(t?-11:11),y:y+h/2}])
      n.ports.push([point(x+w/2,y+h*t),{x:x+w/2,y:y+h*t+(t?-11:11)}])
      lanes.push([x+w*t,y,0,h],[x,y+t*h,w,0])
    }
  }
  for(const [x,y,w,h] of lanes){
    const line=[...roads.values()].filter(p=>p.x>=x-.001&&p.x<=x+w+.001&&p.y>=y-.001&&p.y<=y+h+.001)
      .sort((a,b)=>a.x+a.y-b.x-b.y)
    for(let i=1;i<line.length;i++){
      line[i-1].near.add(line[i]);line[i].near.add(line[i-1])
    }
  }
  const cache=new Map()
  function connect(a,b){
    const id=a.name+' → '+b.name
    if(cache.has(id))return cache.get(id)
    const seen=new Set(),queue=a.ports.map(([p,start])=>({p,path:[start,p],cost:0}))
    while(queue.length){
      queue.sort((a,b)=>b.cost-a.cost)
      const {p,path,cost}=queue.pop()
      if(seen.has(p))continue
      seen.add(p)
      const dst=b.ports.find(([z])=>z===p)
      if(dst){path.push(dst[1]);cache.set(id,path);return path}
      for(const q of p.near)if(!seen.has(q))queue.push({p:q,path:[...path,q],cost:cost+Math.hypot(p.x-q.x,p.y-q.y)})
    }
  }
  function drawEdges(){
    const groups=new Map(),focus=hover?.type?hover:selected?.type?selected:null
    for(const e of links){
      const a=endpoint(e.source,e.from),b=endpoint(e.target,e.to)
      if(a===b)continue
      if(a.frame!==serial||b.frame!==serial)continue
      if([a,b].some(n=>{
        const {x,y,w,h}=n.box,mx=x+w/2,my=y+h/2
        return mx<0||mx>W-(!$('detail').hidden?380:0)||my<0||my>H
      }))continue
      const key=JSON.stringify([title(a),title(b)])
      let row=groups.get(key)
      if(!row)groups.set(key,row={a,b,key,items:[],count:0})
      row.items.push(e);row.count+=e.count
    }
    const rows=[...groups.values()].sort((a,b)=>b.count-a.count)
    const focused=hover?.items?hover:selected?.items?selected:null
    const port=(a,b)=>{
      const dx=(b.x+b.w/2)-(a.x+a.w/2),dy=(b.y+b.h/2)-(a.y+a.h/2)
      const t=.5/Math.max(Math.abs(dx/a.w),Math.abs(dy/a.h),1e-9)
      return {x:a.x+a.w/2+dx*t,y:a.y+a.h/2+dy*t}
    }
    const chosen=rows.filter(r=>focus?r.items.some(e=>matches(focus,e)):focused?r.key===focused.key:false)
    const drawn=[...rows.filter(r=>!chosen.includes(r)).slice(0,Math.max(0,12-chosen.length)),...chosen.slice(0,40)]
    const tags=[]
    for(const row of drawn){
      const a=screen(row.a),b=screen(row.b)
      const top=row.a.type==='group'&&row.b.type==='group'
      const road=top?connect(row.a,row.b)?.map(p=>({x:(p.x-cam.x)*cam.s+W/2,y:(p.y-cam.y)*cam.s+H/2})):null
      const p=road?road[0]:port(a,b),q=road?road.at(-1):port(b,a)
      const dx=q.x-p.x,dy=q.y-p.y,d=Math.hypot(dx,dy)||1
      const bend=clamp(d*.15,12,58)
      const mid={x:(p.x+q.x)/2-dy/d*bend,y:(p.y+q.y)/2+dx/d*bend}
      const hot=chosen.includes(row)
      const path=new Path2D()
      path.moveTo(p.x,p.y)
      if(road){
        for(let i=1;i<road.length-1;i++){
          const t=road[i],next=road[i+1]
          path.arcTo(t.x,t.y,next.x,next.y,4)
        }
        path.lineTo(q.x,q.y)
      }else path.quadraticCurveTo(mid.x,mid.y,q.x,q.y)
      ctx.lineWidth=hot?1.85:.7+Math.log2(row.count+1)*.07
      ctx.strokeStyle=hot?'#2562a9b5':focus||focused?'#70839a24':top?'#607c9b86':'#607c9b47'
      if(kind||row.items.every(e=>e.status==='candidate'))ctx.strokeStyle=row.items.every(e=>e.status==='candidate')?'#b2762bc9':'#2d68a8ac'
      if(row.items.every(e=>e.status==='candidate'))ctx.setLineDash([5,4])
      ctx.stroke(path);ctx.setLineDash([])
      const tip=road?road.at(-2):mid,angle=Math.atan2(q.y-tip.y,q.x-tip.x)
      ctx.save();ctx.translate(q.x,q.y);ctx.rotate(angle)
      ctx.fillStyle=ctx.strokeStyle;ctx.beginPath();ctx.moveTo(0,0);ctx.lineTo(-8,-3.6);ctx.lineTo(-8,3.6);ctx.fill();ctx.restore()
      let x=(p.x+2*mid.x+q.x)/4,y=(p.y+2*mid.y+q.y)/4
      if(road){
        const segs=road.slice(1).map((t,i)=>({x:(t.x+road[i].x)/2,y:(t.y+road[i].y)/2,width:Math.abs(t.x-road[i].x)}))
        const label=segs.sort((a,b)=>b.width-a.width).find(t=>t.width>60&&tags.every(l=>Math.abs(l.x-t.x)>36||Math.abs(l.y-t.y)>22))
        if(label){x=label.x;y=label.y;tags.push(label)}
        else x=-100
      }
      if(hot||(!focused&&!focus&&top&&d>118)){
        const w=String(row.count).length*7+13
        rect(x-w/2,y-9,w,18,9,hot?'#2562a9':'#ffffffef','#dbe3ed')
        text(String(row.count),x-w/2+6,y+4,w+1,11,600,hot?'white':'#466583')
      }
      routes.push({...row,path,x,y})
    }
  }
  const node=(el,value,parent)=>{
    const item=document.createElement(el)
    item.textContent=value
    parent.append(item)
    return item
  }
  const action=(el,label,run)=>{
    const button=node('button',label,el)
    button.onclick=run
    return button
  }
  function copy(path,btn){
    const fallback=()=>{
      const area=node('textarea',path,$('detail'))
      area.select()
      if(document.execCommand('copy')){area.remove();btn.textContent='已复制'}
    }
    if(navigator.clipboard)navigator.clipboard.writeText(path).then(()=>btn.textContent='已复制',fallback)
    else fallback()
  }
  function sourceButton(el,repo,path,line,commit){
    const pin={...pins.get(repo)};if(commit)pin.commit=commit
    if(!commit){const btn=action(el,'复制路径',()=>copy(path,btn))}
    if(!pin.web||!/^https:\/\//i.test(pin.web)||!/^[a-f0-9]{7,64}$/i.test(pin.commit)||path.split('/').some(s=>s==='.'||s==='..'||!s))return
    let url
    try{url=new URL(pin.web)}catch{return}
    if(url.username||url.password||url.search||url.hash||url.protocol!=='https:')return
    url.pathname=url.pathname.replace(/\/$/,'')+'/blob/'+pin.commit+'/'+path.split('/').map(encodeURIComponent).join('/')
    if(line)url.hash='L'+line
    const link=node('a','打开源码 ↗',el)
    link.href=url.href;link.rel='noopener noreferrer';link.target='_blank'
    link.style.cssText='color:#285992;text-decoration:none;padding:5px'
  }
  function dismiss(){
    window.atlasCitations();$('detail').hidden=true
    detailNode=selected=null;refresh()
  }
  function inspect(n,at){
    const file=n.type==='file'
    const current=file?pins.get(n.repo).commit:null
    const versions=file?[...new Set(links.filter(e=>matches(n,e)).map(e=>
      (belongs(n,e.source,e.from)?e.sourceCommit:e.targetCommit)||current))]:[]
    const id=at?.id||(versions.includes(current)?current:versions[0]||current)
    const body=file&&snapshot.texts?.[[n.repo,id,n.path].join('/')]
    const full=typeof body==='string'
    window.atlasCitations();selected=detailNode=n
    const el=$('detail')
    el.classList.toggle('reader',full);el.replaceChildren();el.hidden=false;el.scrollTop=0
    const row=node('div','',el);row.className='row'
    node('strong',n.items?'关联证据':hierarchy(n),row)
    const close=action(row,'×',dismiss);close.setAttribute('aria-label','关闭详情')
    if(n.items)node('p',n.caption||title(n.a)+' → '+title(n.b),el)
    else{
      if(n.repo)node('small',title(n)+' · '+(id||pins.get(n.repo).commit).slice(0,12)+(file&&id!==current?' · 其他版本':''),el)
      if(n.type==='file'){
        const actions=node('div','',el);actions.className='row';sourceButton(actions,n.repo,n.path,at?.line,id)
        if(full){
          for(const v of versions)if(v!==id)action(actions,'切至 '+v.slice(0,8),()=>inspect(n,{id:v}))
        }
        const snippet=pins.get(n.repo).preview?.[n.path]
        if(!full&&snippet?.lines?.length&&!links.some(e=>matches(n,e))){
          const pre=node('pre','',el)
          pre.style.cssText='overflow:auto;background:#f4f7fb;padding:10px;border-radius:9px;font:12px/1.6 ui-monospace,Menlo,monospace;max-height:33vh'
          const evidence=new Set()
          for(const e of links)if(matches(n,e)&&(!historical(e)||e.sameFiles))evidence.add(e.source===n.repo&&e.from===n.path?e.line:e.endLine)
          snippet.lines.forEach((raw,i)=>{
            const num=snippet.line+i
            const row=node('span',num+'  '+raw+'\n',pre)
            if(evidence.has(num))row.style.cssText='color:#125799;background:#dbeafe'
          })
        }
      }else{
        node('small',fmt(n.n)+' 个文件',el)
        action(el,'进入'+names[n.type]+' →',()=>enter(n))
      }
    }
    const items=n.items??links.filter(e=>matches(n,e)&&(!file||
      ((belongs(n,e.source,e.from)?e.sourceCommit:e.targetCommit)||current)===id))
    node('small',fmt(items.reduce((s,e)=>s+e.count,0))+' 条关联记录',el)
    if(items.some(e=>e.kind==='gn-external'))node('small','GN 关系仅核实了静态依赖声明。',el)
    if(!items.length)node('p','当前筛选下没有关联来源。',el)
    const anchors=new Map()
    for(const e of items){
      const src={repo:e.source,path:e.from,line:e.line,raw:e.text,id:e.sourceCommit||pins.get(e.source).commit}
      const dst={repo:e.target,path:e.to,line:e.endLine,raw:e.targetText,id:e.targetCommit||pins.get(e.target).commit}
      const reverse=n.type&&!belongs(n,src.repo,src.path)
      const [here,there]=reverse?[dst,src]:[src,dst]
      const key=full?here.line:JSON.stringify(here)
      if(!anchors.has(key))anchors.set(key,{here,refs:[]})
      anchors.get(key).refs.push({there,e,reverse})
    }
    const list=[...anchors.values()]
    if(n.type==='file')list.sort((a,b)=>a.here.line-b.here.line)
    const lines=full?body.split('\n'):[]
    let start=0
    function renderChips(block,refs){

        for(const {there,e,reverse} of refs){
          const host=node('span','',block)
          const state=e.status==='candidate'?'待核对':e.kind==='call'?'调用形状已核验':'已核验'
          const info=(e.relation||labelsByKind[e.kind])+' · '+state+(historical(e)?' · 其他版本':'')
          const location=(reverse?'← ':'')+there.path.split('/').pop()+':'+there.line
          window.atlasCitations(host,{location,title:info+'\n'+e.resource.replace(/^条款实现/,'对应实现'),
            excerpt:there.repo+' / '+there.path+' @ '+there.id.slice(0,12)+'\n'+there.raw},()=>{
              const foot=node('section','',host)
              host.querySelectorAll('section').forEach(x=>{if(x!==foot)x.remove()})
              foot.style.cssText='padding:10px;background:#f4f7fb;border-radius:9px;margin:6px 0'
              node('small',info,foot)
              node('div',e.resource.replace(/^条款实现/,'对应实现'),foot)
              node('small',there.repo+' / '+there.path+' · L'+there.line+' · '+there.id.slice(0,12),foot).title=there.id
              node('span',there.raw,foot).className='quote code'
              const bar=node('div','',foot);bar.className='row'
              sourceButton(bar,there.repo,there.path,there.line,there.id)
              action(bar,'定位文件',()=>enter(locate(there.repo,there.path),there))
              action(bar,'收起',()=>foot.remove())
            })
        }
    }
    if(full){
      const content=node('div','',el)
      content.className='source-file'+(/\.(md|rst|markdown)$/i.test(n.path)?' prose':'')
      const focus=at?.line||list[0]?.here.line||1
      let target
      lines.forEach((raw,i)=>{
        const line=i+1
        const row=node('div','',content)
        row.dataset.line=line
        if(line===focus)target=row
        const anchor=anchors.get(line)
        const quote=node('span',raw||' ',row)
        if(anchor){
          quote.className='quote'
          renderChips(row,anchor.refs)
        }
      })
      if(target)requestAnimationFrame(()=>{if(target.isConnected)el.scrollTop=Math.max(0,target.offsetTop-138)})
      refresh();return
    }
    function more(){
      for(const {here,refs} of list.slice(start,start+12)){
        const block=node('article','',el)
        const meta=node('div','',block);meta.className='row'
        const {repo,path,line,raw,id}=here
        node('small',repo+' / '+path+' · L'+line,meta)
        sourceButton(meta,repo,path,line,id)
        node('small',(id===pins.get(repo).commit?'':'来源版本 · ')+id.slice(0,12),block).title=id
        const quote=node('span',raw,block)
        quote.className=/\.(md|rst|markdown)$/i.test(path)?'quote':'quote code'
        action(meta,'阅读',()=>enter(locate(repo,path),here))
        renderChips(block,refs)
      }
      start+=12
      if(start<list.length){
        const btn=action(el,'查看更多 · 余 '+(list.length-start)+' 处',()=>{btn.remove();more()})
      }
    }
    more();refresh()
  }
  function hit(x,y){
    ctx.save();ctx.setTransform(1,0,0,1,0,0);ctx.lineWidth=11
    const route=routes.findLast(e=>Math.abs(e.x-x)<13&&Math.abs(e.y-y)<10)||routes.findLast(e=>ctx.isPointInStroke(e.path,x,y))
    ctx.restore()
    return route||visible.findLast(n=>contains(n.box,x,y))
  }
  function remember(){
    history.push({...goal})
    if(history.length>60)history.shift()
  }
  function clearHint(){hover=null;$('tip').hidden=true}
  function enter(n,at){
    if(!n)return
    remember();clearHint();dismiss()
    const file=n.type==='file'
    const s=file?Math.min(W*.30/n.w,Math.max(Math.min(315,W*.3)/n.w,H*.42/n.h)):Math.min((W-80)/n.w,(H-170)/n.h)
    goal={x:n.x+n.w/2+(file&&W>800?170/s:0),y:n.y+n.h/2,s:Math.max(base,Math.min(1e14,s))}
    if(file)inspect(n,at)
    refresh()
  }
  function zoom(f,x=W/2,y=H/2){
    const s=clamp(goal.s*f,base*.55,1e14)
    goal={x:goal.x+(x-W/2)*(1/goal.s-1/s),y:goal.y+(y-H/2)*(1/goal.s-1/s),s}
    clearHint();refresh()
  }
  let lastWheel=0
  canvas.addEventListener('wheel',e=>{
    e.preventDefault()
    if(performance.now()-lastWheel>420)remember()
    lastWheel=performance.now()
    zoom(Math.exp(-clamp(e.deltaY*(e.deltaMode?20:1)*(e.ctrlKey?.009:.0028),-.85,.85)),e.clientX,e.clientY)
  },{passive:false})
  canvas.onpointerdown=e=>{
    if(e.button)return
    $('results').hidden=true;clearHint()
    canvas.setPointerCapture(e.pointerId)
    drag={x:e.clientX,y:e.clientY,cam:{...cam},moved:false}
  }
  canvas.onpointermove=e=>{
    const x=e.clientX,y=e.clientY
    if(active&&!drag){clearHint();return}
    if(drag){
      if(Math.hypot(x-drag.x,y-drag.y)>3){
        if(!drag.moved)remember()
        drag.moved=true;canvas.style.cursor='grabbing'
        cam=goal={...drag.cam,x:drag.cam.x-(x-drag.x)/drag.cam.s,y:drag.cam.y-(y-drag.y)/drag.cam.s}
        refresh()
      }
      return
    }
    const n=hit(x,y)
    canvas.style.cursor=n?'pointer':'grab'
    if(n===hover)return
    hover=n;refresh()
    const t=$('tip')
    t.hidden=!n
    if(!n)return
    const desc=n.items?title(n.a)+' → '+title(n.b):title(n)
    t.replaceChildren();node('strong',desc,t)
    node('small',n.items?fmt(n.count)+' 条记录 · 单击查看原文':names[n.type]+' · '+fmt(n.n)+' 个文件  ·  '+(n.type==='file'?'单击查看详情':'双击进入'),t)
    t.style.left=Math.max(8,Math.min(W-t.offsetWidth-12,x+14))+'px'
    t.style.top=Math.max(8,Math.min(H-t.offsetHeight-12,y+16))+'px'
  }
  canvas.onpointerup=e=>{
    if(drag&&!drag.moved){
      const n=hit(e.clientX,e.clientY)
      if(n)inspect(n);else dismiss()
    }
    drag=null;canvas.style.cursor='grab'
  }
  canvas.onpointercancel=()=>drag=null
  canvas.onpointerleave=()=>{clearHint();refresh()}
  canvas.ondblclick=e=>{
    const n=hit(e.clientX,e.clientY)
    if(n&&!n.items)enter(n)
  }
  const goBack=()=>{clearHint();dismiss();goal=history.pop()??center();refresh()}
  $('fit').onclick=()=>{remember();clearHint();dismiss();goal=center();refresh()}
  $('plus').onclick=()=>{remember();zoom(1.6)}
  $('minus').onclick=()=>{remember();zoom(.625)}
  refresh()

  const input=$('query'),results=$('results')
  let debounce
  input.oninput=()=>{
    clearTimeout(debounce)
    const q=input.value.toLowerCase().trim()
    results.hidden=true;results.replaceChildren()
    if(!q)return
    debounce=setTimeout(()=>{
      const hits=[],seen=new Set()
      function add(repo,path){
        const key=repo+'/'+path
        if(!seen.has(key)){seen.add(key);hits.push({repo,path})}
      }
      for(const r of repositories)if(r.repo.toLowerCase().includes(q))add(r.repo,'')
      outer:for(const r of repositories){
        const prefix=r.repo.toLowerCase()+'/'
        const term=q.startsWith(prefix)?q.slice(prefix.length):q
        for(const f of r.files){
          const at=f.toLowerCase().indexOf(term)
          if(at<0)continue
          const slash=f.indexOf('/',at+term.length-1)
          if(slash>=0)add(r.repo,f.slice(0,slash+1))
          if(slash<0||q.includes('/'))add(r.repo,f)
          if(hits.length>=28)break outer
        }
      }
      for(const {repo,path} of hits)action(results,repo+(path?' / '+path:''),()=>{
        input.value='';results.hidden=true;enter(locate(repo,path));canvas.focus()
      })
      if(!hits.length)node('small','没有匹配路径',results)
      results.hidden=false
    },100)
  }
  addEventListener('keydown',e=>{
    if(e.key==='Escape'){
      if(!results.hidden)results.hidden=true
      else if(!$('detail').hidden)dismiss()
      else goBack()
      return
    }

    if(document.activeElement===input){
      if(e.key==='Enter'&&!results.hidden)results.querySelector('button')?.click()
      return
    }
    if(e.key==='/'){e.preventDefault();input.focus()}
    if(e.key==='+'||e.key==='=')$('plus').click()
    if(e.key==='-')$('minus').click()
    if(e.key==='Enter'&&document.activeElement===canvas){
      const n=visible.findLast(v=>contains(v.box,W/2,H/2))
      if(n)enter(n)
    }
    if(e.key.startsWith('Arrow')&&document.activeElement===canvas){
      e.preventDefault()
      goal={...goal,x:goal.x+(e.key==='ArrowRight'?100:e.key==='ArrowLeft'?-100:0)/goal.s,
        y:goal.y+(e.key==='ArrowDown'?100:e.key==='ArrowUp'?-100:0)/goal.s}
      refresh()
    }
  })
  addEventListener('resize',resize)
  $('loading').hidden=true
  resize()
}
