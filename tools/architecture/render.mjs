// Run from a checkout with desktop dependencies, Playwright and a Chromium
// browser installed. No server, repository access or external requests.
import {createRequire} from 'node:module'
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {readFile,writeFile,mkdir,stat} from 'node:fs/promises'
import {gzipSync} from 'node:zlib'
import {basename,join,resolve} from 'node:path'
import {fileURLToPath,pathToFileURL} from 'node:url'
const root=fileURLToPath(new URL('../../apps/desktop/',import.meta.url))
const require=createRequire(join(root,'package.json'))
const {build}=await import(pathToFileURL(require.resolve('vite')).href)
const [input,directory]=process.argv.slice(2)
if(!input||!directory)throw Error('node tools/architecture/render.mjs INPUT.json OUTPUT_DIRECTORY')
if((await stat(input)).size>384*1024*1024)throw Error('Use the production overview.json for large workspaces.')
function browser(){
  try{return require('playwright').chromium}catch(e){
    if(e.code!=='MODULE_NOT_FOUND')throw e
    return require(join(execFileSync('npm',['root','-g'],{encoding:'utf8'}).trim(),'playwright')).chromium
  }
}
const output=resolve(directory)
await mkdir(output,{recursive:true})
const bundle=await build({root,configFile:false,logLevel:'error',publicDir:false,
  define:{'process.env.NODE_ENV':JSON.stringify('production')},
  resolve:{alias:{'@':join(root,'src')}},
  build:{write:false,target:'es2022',lib:{entry:join(root,'src/pages/architecture/offline.tsx'),formats:['iife'],name:'TriAIArchitecture'}}
})
const parts=[bundle].flat().flatMap(part=>part.output)
const scripts=parts.filter(p=>p.type==='chunk')
if(scripts.length!==1)throw Error('Expected a single offline javascript bundle')
const js=scripts[0].code.replace(/<\/script/ig,'<\\/script')
const css=parts.filter(p=>p.type==='asset'&&p.fileName.endsWith('.css')).map(p=>p.source).join('\n')
const digest=createHash('sha256').update(js).digest('base64')
const bytes=await readFile(input)
const html=join(output,'architecture.html')
await writeFile(html,'<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">'+
  '<meta name="viewport" content="width=device-width,initial-scale=1">'+
  '<meta http-equiv="Content-Security-Policy" content="default-src \'none\'; script-src \'sha256-'+digest+
  '\'; style-src \'unsafe-inline\'; img-src blob: data:; base-uri \'none\'; form-action \'none\'">'+
  '<title>TriAI · 系统架构</title><style>'+css+
  ':root{--ink:#213049;--dim:#56667e;--panel:white;--line:#dfe5ee;--hover:#f3f6fb;--radius:8px;--text-body:13px;--space-sm:6px;--space-md:10px}'+
  'body{margin:0;background:white;color:var(--ink);font-family:-apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif}'+
  '#architecture{height:100dvh;box-sizing:border-box;padding:18px}</style></head><body>'+
  '<main id="architecture">正在载入离线架构快照…</main><script id="snapshot" type="application/octet-stream">'+
  gzipSync(bytes).toString('base64')+'</script><script>'+js+'</script></body></html>')
// Never overwrite the full production release with its reduced projection.
const json=join(output,basename(input)==='overview.json'?'overview.json':'architecture.json')
if(resolve(input)!==json)await writeFile(json,bytes)
const driver=browser()
const chrome=await driver.launch(process.env.CHROME_PATH?{executablePath:process.env.CHROME_PATH}:{
  channel:process.platform==='darwin'?'chrome':undefined,
})
try {
  const page=await chrome.newPage({offline:true,viewport:{width:1440,height:950}})
  page.on('pageerror',err=>console.error(err))
  page.on('console',m=>{if(m.type()==='error')console.error(m.text().slice(0,250))})
  await page.goto(pathToFileURL(html).href,{waitUntil:'domcontentloaded',timeout:120000})
  await page.waitForSelector('.ar-diagram,#architecture[role=alert]',{timeout:120000})
  const failure=await page.locator('#architecture[role=alert]').count()
  if(failure)throw Error(await page.locator('#architecture').innerText())
  const manifest={}
  for(const view of (process.argv.includes('--overview-only')?['overview','direct']:process.argv.includes('--direct-only')?['direct']:['overview','direct','dependencies','components','capabilities','products','specification','runtime','impact'])){
    if(view!=='overview')await page.evaluate(v=>{location.hash=v},view)
    const current=page.locator('[data-view="'+view+'"]')
    if(view==='direct'){
      await current.waitFor({timeout:60000})
      if(!await current.locator('svg.ar-diagram').count())continue
    }
    const diagram=current.locator('svg.ar-diagram')
    await diagram.waitFor({timeout:60000})
    const exportView=async name=>{
      const {svg,png,summary}=await diagram.evaluate(async svg=>{
        const markup=new XMLSerializer().serializeToString(svg)
        const img=new Image()
        const url=URL.createObjectURL(new Blob([markup],{type:'image/svg+xml'}))
        img.src=url
        await img.decode()
        const canvas=document.createElement('canvas')
        const scale=Math.min(2,7200/Math.max(img.naturalWidth,img.naturalHeight))
        canvas.width=Math.round(img.naturalWidth*scale)
        canvas.height=Math.round(img.naturalHeight*scale)
        const context=canvas.getContext('2d')
        context.drawImage(img,0,0,canvas.width,canvas.height)
        URL.revokeObjectURL(url)
        return {svg:markup,png:canvas.toDataURL().split(',')[1],summary:svg.querySelector('desc').textContent}
      })
      await writeFile(join(output,name+'.svg'),svg)
      await writeFile(join(output,name+'.png'),Buffer.from(png,'base64'))
      manifest[name]=summary
    }
    const exportPages=async name=>{
      await exportView(name)
      // Include every cross-repository slice. Internal component sets may
      // contain many thousands of facts, so enable exhaustive output on demand.
      if(!['overview','dependencies'].includes(view)&&!process.argv.includes('--all-pages'))return
      const next=current.locator('button[aria-label="下一组关系"]')
      let number=1
      while(await next.count()&&await next.isEnabled()){
        await next.click()
        await exportView(name+'-'+(++number))
      }
    }
    await exportPages(view)
    if(process.argv.includes('--overview-only'))continue
    const reveal=current.locator('button[aria-pressed=false]').first()
    if(await reveal.count()&&Number((await reveal.innerText()).split('·').at(-1))>0){
      await reveal.click()
      await current.locator('button[aria-pressed=true]').first().waitFor()
      await exportPages(view+'-all')
    }
  }
  if(!process.argv.includes('--direct-only'))await writeFile(join(output,'views.json'),JSON.stringify(manifest,null,2)+'\n')
  console.log(manifest)
} finally{await chrome.close()}
