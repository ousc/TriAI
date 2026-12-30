import {build} from 'vite'
await build({configFile:false,build:{
 ssr:'tools/workspace-server.mjs',target:'node24',outDir:'dist-server',
 rollupOptions:{output:{entryFileNames:'workspace-server.mjs'}}
}})
