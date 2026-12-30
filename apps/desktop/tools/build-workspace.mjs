import {build} from 'vite'
import {cp,mkdir,readdir,copyFile} from 'node:fs/promises'

// Keep worker entrypoints, syntax inputs and their relative URLs intact.
await build({configFile:false,build:{
 ssr:'tools/workspace-server.mjs',target:'node24',outDir:'dist-server/tools',
 rollupOptions:{external:id=>id.startsWith('./dev-'),output:{entryFileNames:'workspace-server.mjs'}}
}})
for(const file of await readdir('tools')){
 if(/^(dev-.*|source-image)\.mjs$/.test(file)&&!file.includes('.check.'))
  await copyFile('tools/'+file,'dist-server/tools/'+file)
}
await mkdir('dist-server/src/pages',{recursive:true})
await cp('src/pages/documents','dist-server/src/pages/documents',{recursive:true,
 filter:path=>!path.includes('.test.')&&!path.endsWith('/engine')})
await copyFile('package.json','dist-server/package.json')
