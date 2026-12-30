// Bundled by tools/architecture/render.mjs for local file:// use. No fetch,
// eval or lookup of live workspaces. The data script contains gzip + Base64.
import {createRoot} from 'react-dom/client'
import {Architecture} from './Architecture'
import {Diagram} from "./Diagram"
import {layout,slices} from "./layout"
import {directPlate,indexSnapshot,label,readSnapshot,views,type View} from './model'
const root=document.getElementById('architecture')!
async function launch(){
  const node=document.getElementById('snapshot')!
  const data=node.textContent!
  node.remove()
  let offset=0
  const compressed=new ReadableStream<BufferSource>({
    pull(controller){
      if(offset>=data.length){controller.close();return}
      const block=atob(data.slice(offset,offset+65536))
      offset+=65536
      const bytes=new Uint8Array(block.length)
      for(let j=0;j<block.length;j++)bytes[j]=block.charCodeAt(j)
      controller.enqueue(bytes)
    }
  })
  const snapshot=readSnapshot(await new Response(compressed.pipeThrough(new DecompressionStream('gzip'))).json())
  const app=createRoot(root)
  function show(){
    const fragment=location.hash.slice(1)
    if(fragment==='direct'){
      const plate=directPlate(indexSnapshot(snapshot))
      if(!plate){app.render(<div data-view="direct">当前没有已核验的直接关系</div>);return}
      const {graph,total,kind}=plate
      const spans=new Set<string>()
      for(const e of graph.edges)for(const i of e.supports)for(const v of snapshot.facts[i].evidence)
        spans.add(JSON.stringify([v.file.repo,v.file.path,v.start,v.end]))
      const description=[snapshot.release.slice(0,12),'使用方 → 提供方',graph.edges.length+' / '+total+' 组直接关系',spans.size+' 处证据'].join('   ·   ')
      app.render(<div data-view="direct"><Diagram drawing={layout(slices(graph)[0])} title={label(kind)+(kind==='gn-external'?' · 静态声明':' · 直接关系')}
        description={description} overview={false} roots={graph.roots} setPick={()=>{location.hash='dependencies'}}/></div>)
      return
    }
    const view=Object.hasOwn(views,fragment)?fragment as View:'overview'
    app.render(<Architecture key={view} first={view} snapshot={snapshot}/>)
  }
  show()
  window.addEventListener('hashchange',show)
}
void launch().catch(e=>{root.setAttribute('role','alert');root.textContent='快照无法打开。'+String(e)})
