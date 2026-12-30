import {createRequire} from 'node:module'
import {fileURLToPath} from 'node:url'

// Reuse the desktop reader's Kokonut component inside the offline frame.
export async function citationBundle(){
  const root=fileURLToPath(new URL('../../apps/desktop/',import.meta.url))
  const {build}=await import(createRequire(root+'package.json').resolve('vite'))
  const entry=root+'src/atlas-chip.jsx'
  const result=await build({root,configFile:false,logLevel:'error',
    resolve:{alias:{'@':root+'src'}},
    define:{'process.env.NODE_ENV':'"production"'},
    plugins:[{name:'atlas-chip',resolveId:id=>id===entry?entry:null,load:id=>id===entry?`
      import {DocumentCitation} from './components/kokonutui/ai-citations'
      import {createRoot} from 'react-dom/client'
      import {createPortal} from 'react-dom'
      const root=createRoot(document.createElement('div'))
      const chips=new Map()
      window.atlasCitations=(target,source,onOpen)=>{
        if(target)chips.set(target,createPortal(<DocumentCitation source={source} onOpen={onOpen}/>,target,String(chips.size)))
        else chips.clear()
        root.render([...chips.values()])
      }`:null}],
    build:{write:false,lib:{entry,formats:['iife'],name:'AtlasChip'},minify:true}})
  return [result].flat()[0].output.find(x=>x.type==='chunk').code.trim().replaceAll('</script','<\\/script')
}
