import {organizations,connectivity} from './organizations.mjs'
// Semantic zoom renderer. This layer owns only the canvas, hit testing and camera.
// React owns the controls, search, permissions and evidence reader.
export function mountAtlas(canvas, snapshot, events){
  const {repositories,links:all}=snapshot
  const ctx=canvas.getContext('2d')
  const verified=all.filter(e=>e.status==='verified')
  let links=verified, kind=false, candidate=false
  const touched=new Set()
  // Directory ranges must remain contiguous even for unsorted native indexes.
  const pins=new Map(repositories.map(r=>[r.repo,r.files.some((path,i)=>i>0&&path<r.files[i-1])
    ?{...r,files:r.files.slice().sort()}:r]))
  const colors=[[50,112,166],[35,130,116],[132,99,170],[175,108,57],[79,133,72],[171,86,117],[65,131,150],[104,112,167]]
  const clamp=(n,a,b)=>Math.max(a,Math.min(b,n))
  const rgb=(c,a=1)=>'rgba('+c.join(',')+','+a+')'
  const tone=(c,a)=>rgb(c.map(v=>Math.round(255+(v-255)*a)))
  const byRepo=new Map()
  function make(parent,name,type,n){
    return {name,type,parent,n,weight:1+Math.log2(1+n)**.8,color:parent?.color,repo:parent?.repo,path:'',children:null}
  }
  const root=make(null,'仓库地图','root',repositories.reduce((s,r)=>s+(r.fileCount??r.files.length),0))
  root.children=connectivity(organizations(repositories),all).map(({label,names,sections},i)=>{
    const g=make(root,label,'group',names.reduce((n,r)=>n+(pins.get(r).fileCount??pins.get(r).files.length),0))
    g.color=colors[i%colors.length]
    g.sections=sections
    g.children=names.map(name=>{
      const r=make(g,name,'repo',pins.get(name).fileCount??pins.get(name).files.length)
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
      const header=n.type==='root'||n.type==='group'&&n.children.length===1&&root.children.length===1?0:Math.min(n.h*.085,n.w*.08)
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
    if(!n)return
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
  let W,H,base,cam,goal,active=0,selected,hover,drag,showEdges=true,visible=[],routes=[]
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
  function refresh(){if(W&&H&&!active)active=requestAnimationFrame(frame)}
  function resize(){
    if(!canvas.clientWidth||!canvas.clientHeight)return
    W=canvas.clientWidth;H=canvas.clientHeight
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
    let middle
    function tile(n){
      const b=screen(n),{x,y,w,h}=b
      if(x>W||x+w<0||y>H||y+h<0||Math.min(w,h)<.35)return
      const group=n.type==='group',repo=n.type==='repo',file=n.type==='file'
      const emphasis=hover===n||selected===n
      const min=Math.min(w,h)
      const threshold=group?380:repo?320:250
      const singleton=group&&n.children.length===1&&root.children.length===1
      const reveal=file?0:singleton?1:clamp((Math.sqrt(w*h)-threshold)/100,0,1)*clamp((min-165)/70,0,1)*
        (group?clamp((cam.s/base-1.05)*4,0,1):1)
      const opened=reveal>0&&children(n).length
      const expanded=opened&&reveal>.5
      n.frame=serial;n.open=expanded;n.box=b
      if(contains(b,W/2,H/2))middle=n
      visible.push(n)
      const line=emphasis?rgb(n.color):tone(n.color,group?.38:.26)
      rect(x,y,w,h,Math.min(group?18:10,min*.085),tone(n.color,expanded?.045:file?.045:group?.105:.09),min>6?line:null,emphasis?2:1)
      if(expanded){
        const a=ctx.globalAlpha
        ctx.globalAlpha*=reveal
        for(const c of n.children)tile(c)
        ctx.globalAlpha=a
      }
      if(singleton||w<38||h<19)return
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
          const rows=sample?.lines||links.filter(e=>matches(n,e)).map(e=>belongs(n,e.source,e.from)?e.text:e.targetText).filter(Boolean)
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
        else labels.push(()=>rect(x,y,w,h,Math.min(12,h/6,w/6),null,candidate?'#c28836':'#3672b6',1.7))
      }
    }
    if(showEdges)drawEdges()
    for(const draw of labels)draw()

    events.frame({repo:cam.s/base>1.15?middle?.repo:undefined,zoom:Math.round(cam.s/base*100),back:history.length>0,
      path:selected?.type?title(selected):cam.s/base<1.15||!middle?'':title(middle)})
  }
  function belongs(n,repo,path){
    return n.type==='group'?byRepo.get(repo).parent===n:n.repo===repo&&(n.type==='file'?path===n.path:path.startsWith(n.path))
  }
  function matches(n,e){return belongs(n,e.source,e.from)||belongs(n,e.target,e.to)}
  function endpoint(repo,path){
    let n=byRepo.get(repo).parent
    while(n.frame===serial&&n.open&&n.type!=="file"){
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
        return mx<0||mx>W||my<0||my>H
      }))continue
      const key=JSON.stringify([title(a),title(b)])
      let row=groups.get(key)
      if(!row)groups.set(key,row={a,b,key,items:[],count:0})
      row.items.push(e);row.count+=e.count??1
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
      const unconfirmed=row.items.every(e=>e.status==='candidate')
      if(kind||unconfirmed)ctx.strokeStyle=unconfirmed?'#b2762bc9':'#2d68a8ac'
      if(unconfirmed)ctx.setLineDash([5,4])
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
  function dismiss(){
    selected=null;events.select(null);refresh()
  }
  function inspect(n){
    selected=n
    const label=n.items?title(n.a)+' → '+title(n.b):title(n)
    const items=n.items??links.filter(e=>matches(n,e))
    events.select({label,items,node:n.items?undefined:n})
    refresh()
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

  function clearHint(){hover=null;events.hint(null)}
  function enter(n,at){
    if(!n)return
    remember();clearHint();dismiss()
    const file=n.type==='file'
    let s=file?Math.min(W*.30/n.w,Math.max(Math.min(315,W*.3)/n.w,H*.42/n.h)):Math.min((W-80)/n.w,(H-170)/n.h)
    if(!file&&!n.open)s=Math.max(s,500/Math.sqrt(n.w*n.h),245/Math.min(n.w,n.h),base*1.35)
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

  const abort=new AbortController()
  canvas.addEventListener('wheel',e=>{
    e.preventDefault()
    if(performance.now()-lastWheel>420)remember()
    lastWheel=performance.now()
    zoom(Math.exp(-clamp(e.deltaY*(e.deltaMode?20:1)*(e.ctrlKey?.009:.0028),-.85,.85)),e.offsetX,e.offsetY)

  },{passive:false,signal:abort.signal})
  canvas.onpointerdown=e=>{
    if(e.button)return
    clearHint()
    canvas.setPointerCapture(e.pointerId)
    drag={x:e.offsetX,y:e.offsetY,cam:{...cam},moved:false}
  }
  canvas.onpointermove=e=>{
    const x=e.offsetX,y=e.offsetY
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

    events.hint(!n?null:{x,y,label:n.items?title(n.a)+' → '+title(n.b):title(n),
      description:n.items?fmt(n.count)+' 条来源':names[n.type]+' · '+fmt(n.n)+' 个文件'})
  }
  canvas.onpointerup=e=>{
    if(drag&&!drag.moved){
      const n=hit(e.offsetX,e.offsetY)
      if(n)inspect(n);else dismiss()
    }
    drag=null;canvas.style.cursor='grab'
  }
  canvas.onpointercancel=()=>drag=null
  canvas.onpointerleave=()=>{clearHint();refresh()}
  canvas.ondblclick=e=>{
    const n=hit(e.offsetX,e.offsetY)
    if(n&&!n.items)enter(n)
  }

  function back(){clearHint();dismiss();goal=history.pop()??center();refresh()}
  canvas.onkeydown=e=>{
    if(e.key==='Escape')return selected?dismiss():back()
    if(e.key==='+'||e.key==='='||e.key==='-'){e.preventDefault();remember();zoom(e.key==='-'?.625:1.6)}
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

  }
  const observer=new ResizeObserver(resize)
  observer.observe(canvas);resize()
  return {
    back,dismiss,enter,
    detail(repo,files,edges){
      const pin=pins.get(repo),tile=byRepo.get(repo)
      if(!tile)return
      pins.set(repo,{...pin,files:files.slice().sort()})
      tile.children=null;tile.ready=false;tile.lookup=null
      links=edges
      refresh()
    },
    go(repo,path){enter(locate(repo,path))},
    fit(){remember();clearHint();dismiss();goal=center();refresh()},
    scale(f){remember();zoom(f)},
    edges(show){showEdges=show;refresh()},
    filter(rows,emphasis,pending){
      clearHint();dismiss()
      links=rows;kind=emphasis;candidate=pending
      touched.clear()
      if(kind)for(const e of rows){
        for(let n=locate(e.source,e.from);n;n=n.parent)touched.add(n)
        for(let n=locate(e.target,e.to);n;n=n.parent)touched.add(n)
      }
      refresh()
    },
    dispose(){
      abort.abort()
      observer.disconnect()
      cancelAnimationFrame(active)
      canvas.onpointerdown=canvas.onpointermove=canvas.onpointerleave=canvas.onpointerup=null
      canvas.onpointercancel=canvas.ondblclick=canvas.onkeydown=null
    }
  }
}
