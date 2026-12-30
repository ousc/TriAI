// Bundle the production diagram and precompute each repository's model from
// the same pinned snapshot. The local file viewer needs neither fetch nor a server.
import {createRequire} from 'node:module'
import {fileURLToPath} from 'node:url'
import {readFileSync} from 'node:fs'
import {gzipSync} from 'node:zlib'
import {organizations} from '../../apps/desktop/src/pages/repositories/atlas/organizations.mjs'

export async function embedPreview(client,html,snapshot){
  const root=fileURLToPath(new URL('../../apps/desktop/',import.meta.url))
  const {build}=await import(createRequire(root+'package.json').resolve('vite'))
  const config={root,configFile:false,logLevel:'error',resolve:{alias:{'@':root+'src'}},
    define:{'process.env.NODE_ENV':'"production"'}}
  const modelEntry=root+'src/pages/architecture/stackModel.ts'
  const compilation=await build({...config,build:{target:'es2022',write:false,
    lib:{entry:modelEntry,formats:['es']}}})
  const entryCode=[compilation].flat()[0].output.find(x=>x.type==='chunk').code
  const {stackModel}=await import('data:text/javascript;base64,'+Buffer.from(entryCode).toString('base64'))
  const entries=snapshot.repositories.map(({repo,commit,web})=>{
    const model=stackModel(snapshot,repo)
    const {hierarchy:h}=model
    // Map keys are content identities. Preserve entries and reconstruct the
    // visible level on open instead of duplicating the root file inventory.
    const value=h?{...model,layers:[],unplaced:[]}:model
    const json=JSON.stringify(value,(_,v)=>v instanceof Map?{__triMap:[...v]}:v)
    return {repo,commit,web,payload:gzipSync(json).toString('base64')}
  })
  const entry=root+'src/atlas-preview.jsx'
  const source=readFileSync(new URL('./preview_client.jsx',import.meta.url),'utf8')
  const result=await build({...config,
    plugins:[{name:'preview-host',resolveId:id=>id===entry?entry:null,load:id=>id===entry?source:null}],
    build:{write:false,target:'es2022',lib:{entry,formats:['iife'],name:'AtlasPreview'},minify:true}})
  const output=[result].flat()[0].output
  const css=output.filter(x=>x.type==='asset'&&x.fileName.endsWith('.css')).map(x=>x.source).join('\n')
  const js=output.find(x=>x.type==='chunk').code
  if(!css||!js)throw Error('Missing repository architecture preview bundle')
  const data=(id,value)=>'<script type="application/json" id="'+id+'">'+JSON.stringify(value).replaceAll('<','\\u003c')+'</script>'
  const begin='<!-- TriAI repository preview -->',end='<!-- end TriAI repository preview -->'
  const legacy=client.indexOf("customElements.define('triai-architecture',MapPreview)")
  const first=legacy>=0?client.lastIndexOf('<script>',legacy):client.indexOf(begin)
  const last=legacy>=0?client.indexOf('</script>',legacy):client.indexOf(end)
  if(first<0||last<=first)throw Error('Cannot identify the repository preview')
  const content=begin+data('triai-repos',{css,entries,groups:organizations(entries)})+
    data('triai-map',html)+'<script>'+js.replace(/<\/script/gi,'<\\/script')+'</script>'+end
  return client.slice(0,first)+content+client.slice(last+(legacy>=0?9:end.length))
}
