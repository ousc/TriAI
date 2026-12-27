// Linux server, provisioned Playwright and Chromium only.
// node apps/desktop/e2e/density.cjs <new-artifact-directory>
// Build the existing dense-reading fixture in a disposable directory.
// No desktop dist, sample entry, native bridge or running Vite server required.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const {createServer} = require('node:http')
const {tmpdir} = require('node:os')
const {join,resolve,extname} = require('node:path')
const {createHash} = require('node:crypto')
const {chromium} = require('playwright')

const app = resolve(__dirname,'..')
const entry = 'src/pages/tests/denseReading/index.html'
const viewport = {width:1200,height:860}
const selectors = {
  events:'[aria-label="事件泳道"]',
  matrix:'[aria-label="差异阅读区"]',
  calls:'[aria-label="调用列表 root"]',
}
const digest = data => createHash('sha256').update(data).digest('hex')

// Track all independently windowed lists, including intermediate renders and
// nested branches. A child list is not an extra row of its parent's window.
function instrument() {
  const metrics = {peak:0, windows:0, firstPaintMs:null}
  window.denseMetrics = metrics
  const frame = () => new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))
  window.denseFrame = frame
  let pending = false
  new MutationObserver(()=>{
    const windows = document.querySelectorAll('[data-reading-window]')
    metrics.windows = Math.max(metrics.windows,windows.length)
    const counts = new Map()
    for (const row of document.querySelectorAll('[data-read-row]')) {
      const owner = row.closest('[data-reading-window]')
      counts.set(owner,(counts.get(owner)??0)+1)
    }
    metrics.peak = Math.max(metrics.peak,...counts.values())
    if (metrics.peak && !pending) {
      pending = true
      const mark = performance.getEntriesByName('reader-start')[0]
      frame().then(()=>{metrics.firstPaintMs = performance.now()-mark.startTime})
    }
  }).observe(document,{childList:true,subtree:true})
}

async function main() {
  assert(process.argv[2],'Provide a new artifact directory')
  const out = resolve(process.argv[2])
  fs.mkdirSync(out)
  const temp = fs.mkdtempSync(join(tmpdir(),'triai-density-'))
  const report = {host:'isolated-browser-fixture',render:'vite-production',viewport,
    timings:'performance.now to two animation frames, including browser driver waits for interactions',
    inputs:{events:8192,lanes:64,matrix:8192,filtered:4096,calls:384,pages:6,pageSize:64,
      repeatedBoundaries:5,depth:10}, steps:[], views:{}, errors:[],complete:false}
  let browser, page, server, view, step = 'build'
  try {
    const {build} = await import('vite')
    await build({root:app,configFile:false,publicDir:false,logLevel:'error',base:'/',
      build:{outDir:temp,emptyOutDir:false,rolldownOptions:{input:join(app,entry)}}})
    const html = fs.readFileSync(join(temp,entry))
    report.inputSha256 = digest(fs.readFileSync(join(app,'src/pages/tests/denseReading/inputs.ts')))
    report.htmlSha256 = digest(html)
    const mime = {'.css':'text/css','.js':'text/javascript'}
    server = createServer((req,res)=>{
      const path = new URL(req.url,'http://127.0.0.1/').pathname
      if (path === '/') {
        res.writeHead(200,{'content-type':'text/html; charset=utf-8'})
        return res.end(html)
      }
      if (!/^\/assets\/[A-Za-z0-9_.-]+\.(js|css)$/.test(path)) {
        res.writeHead(404)
        return res.end()
      }
      fs.readFile(join(temp,path),(error,bytes)=>{
        res.writeHead(error?404:200,{'content-type':mime[extname(path)]})
        res.end(error?'':bytes)
      })
    })
    await new Promise((done,reject)=>{
      server.once('error',reject)
      server.listen(0,'127.0.0.1',done)
    })
    const url = 'http://127.0.0.1:'+server.address().port+'/?'
    step = 'chromium'
    browser = await chromium.launch(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{})
    report.engine = 'Chromium '+browser.version()
    page = await browser.newPage({viewport,reducedMotion:'reduce'})
    page.setDefaultTimeout(15000)
    page.on('pageerror',error=>report.errors.push(error.message))
    await page.addInitScript(instrument)
    const button = name=>page.getByRole('button',{name,exact:true})
    const screen = () => page.locator(selectors[view])
    const clock = () => page.evaluate(()=>performance.now())
    const shot = name=>page.screenshot({path:join(out,name+'.png')})
    async function read(phase,size,start) {
      step = view+'/'+phase
      const state = await screen().evaluate(async (root,{view,start})=>{
        await window.denseFrame()
        const rows = [...root.querySelectorAll('[data-read-row]')].filter(
          row=>row.closest('[data-reading-window]')===root)
        const items = rows.map(row=>{
          const index = Number(row.dataset.readRow)
          if (view==='matrix') return {index,id:row.querySelector('th').textContent,
            before:row.querySelector('[data-column=before]').textContent,
            after:row.querySelector('[data-column=after]').textContent.split(' · ')[0]}
          const node = row.querySelector(view==='events'?'.time-event':'[data-call-path]')
          const id = view==='events'?node.textContent.split(' · ')[1]:node.dataset.callPath
          return {index,id,pressed:node.getAttribute('aria-pressed')==='true',
            site:node.querySelector('small')?.textContent, setSize:row.getAttribute('aria-setsize')}
        })
        return {items,scroll:root.scrollTop,peak:window.denseMetrics.peak,
          windows:window.denseMetrics.windows,ms:start===null?window.denseMetrics.firstPaintMs:performance.now()-start}
      },{view,start})
      const {items,...metrics} = state
      const summary = {view,phase,size,...metrics,mounted:items.length,first:items[0]?.id,last:items.at(-1)?.id,
        selected:items.filter(item=>item.pressed).map(item=>item.id)}
      report.steps.push(summary)
      assert(Number.isFinite(state.ms) && state.ms>=0,'missing browser time')
      assert(items.length>0 && items.length<=32 && state.peak<=32,'unbounded window')
      assert.equal(new Set(items.map(item=>item.id)).size,items.length,'duplicate row identity')
      items.forEach(({index},offset)=>assert.equal(index,items[0].index+offset,'non-contiguous positions'))
      report.views[view]={peak:state.peak,windows:state.windows}
      return items
    }
    async function visit(kind,size) {
      view=kind
      step=view+'/initial'
      await page.goto(url+kind)
      await page.waitForFunction(()=>window.denseMetrics.firstPaintMs!==null)
      return read('initial',size,null)
    }
    async function jump(end,size,phase) {
      step=view+'/'+phase
      const t=await clock()
      await screen().evaluate((node,end)=>{node.scrollTop=end?node.scrollHeight:0},end)
      await screen().locator('[data-read-row="'+(end?size-1:0)+'"]').first().waitFor({state:'attached'})
      return read(phase,size,t)
    }

    assert.equal((await visit('events',8192))[0].id,'e0')
    assert.equal((await jump(true,8192,'end')).at(-1).id,'e8191')
    const lastEvent=screen().locator('.time-event[data-read-index="8191"]')
    await lastEvent.click()
    await page.getByText('选中事件 · 接收 · e8191',{exact:true}).waitFor()
    assert((await jump(false,8192,'leave')).every(row=>!row.pressed))
    assert.equal(await lastEvent.count(),0)
    const returned=await jump(true,8192,'return')
    assert.deepEqual(returned.filter(row=>row.pressed).map(row=>row.id),['e8191'])
    await shot('events-return')

    function checkColumns(items,changed,swapped) {
      for (const row of items) {
        const n=changed?row.index*2+1:row.index
        assert.equal(row.id,'api-'+n)
        assert.equal(row.before,(swapped?'candidate-':'baseline-')+n)
        assert.equal(row.after,(swapped?'baseline-':'candidate-')+n)
      }
    }
    checkColumns(await visit('matrix',8192),false,false)
    checkColumns(await jump(true,8192,'end'),false,false)
    let t=await clock()
    await page.getByLabel('仅看变更').check()
    await page.getByText('api-1',{exact:true}).waitFor()
    checkColumns(await read('filter',4096,t),true,false)
    t=await clock()
    await button('交换版本').click()
    await page.getByText('candidate-1',{exact:true}).waitFor()
    checkColumns(await read('swap',4096,t),true,true)
    checkColumns(await jump(true,4096,'filtered-end'),true,true)
    await shot('matrix-swapped')

    const observed = new Map()
    function inspect(items, complete) {
      for (const row of items) {
        const name='f'+row.index
        assert.equal(row.site,'site-'+name+' · t')
        assert.equal(row.id,'root/'+encodeURIComponent(JSON.stringify(['root',name,'site-'+name,'t','h-'+name])))
        if (complete) assert.equal(row.setSize,'384')
        if (observed.has(row.index)) assert.equal(observed.get(row.index),row.id)
        observed.set(row.index,row.id)
      }
    }
    inspect(await visit('calls',64),false)
    for (let i=1;i<=6;i++) {
      if (i>1) {
        t=await clock()
        await button('更多调用').click()
        await page.evaluate(()=>window.denseFrame())
        inspect(await read('page-'+i,64*i,t),i===6)
      }
      const tail=await jump(true,64*i,'tail-'+i)
      inspect(tail,i===6)
      assert.equal(tail.at(-1).index,64*i-1)
    }
    assert.equal(await button('更多调用').count(),0)
    const lastPath=observed.get(383)
    const lastCall=screen().locator('[data-call-path][data-read-index="383"]')
    await lastCall.click()
    await page.getByRole('heading',{name:'f383',exact:true}).waitFor()
    const first=await jump(false,384,'leave')
    assert(first.every(row=>!row.pressed))
    assert.equal(await lastCall.count(),0)
    // Advance by a measured row position instead of relying on a fixed CSS
    // height. Every pair of adjacent windows must overlap without gaps.
    const ids=new Set()
    let current=first
    for(let i=0;i<64;i++){
      inspect(current,true)
      for(const row of current) ids.add(row.index)
      if(current.at(-1).index===383) break
      const previous=current
      t=await clock()
      await screen().evaluate(root=>{
        const row=root.querySelectorAll(':scope > ul > li[data-read-row]')[20]
        root.scrollTop+=row.getBoundingClientRect().top-root.getBoundingClientRect().top+1
      })
      current=await read('traverse-'+i,384,t)
      assert(current[0].index<=previous.at(-1).index+1,'skipped positions')
      assert(current.at(-1).index>previous.at(-1).index,'scroll stalled')
    }
    assert.equal(ids.size,384)
    assert.equal(new Set(observed.values()).size,384)
    current=await jump(true,384,'return')
    assert.deepEqual(current.filter(row=>row.pressed).map(row=>row.id),[lastPath])
    assert.equal(await lastCall.getAttribute('data-call-path'),lastPath)
    report.calls={unique:ids.size,first:observed.get(0),last:lastPath,retained:true}
    await shot('calls-return')
    t=await clock()
    for(let depth=0;depth<10;depth++){
      step='calls/expand-'+depth
      await button('展开 f383'+'.child'.repeat(depth)).click()
    }
    await button('展开 f383'+'.child'.repeat(10)).waitFor({state:'attached'})
    const expanded=await read('expand-10',384,t)
    inspect(expanded,true)
    assert.equal(await page.locator('[data-reading-window]').count(),11)
    assert.equal(await lastCall.getAttribute('aria-pressed'),'true')
    await shot('calls-expanded')
    assert.deepEqual(report.errors,[])
    report.complete=true
  } catch(error) {
    report.failure={step,error:error.message}
    if(page) await page.screenshot({path:join(out,'failure.png'),timeout:3000}).catch(()=>{})
    throw error
  } finally {
    fs.writeFileSync(join(out,'density.json'),JSON.stringify(report,null,2)+'\n')
    await browser?.close()
    if(server?.listening) await new Promise(done=>server.close(done))
    fs.rmSync(temp,{recursive:true,force:true})
  }
}
main().catch(error=>{console.error(error);process.exitCode=1})
