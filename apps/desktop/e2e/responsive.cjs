// Remote only: node apps/desktop/e2e/responsive.cjs apps/desktop/dist <artifact-dir>
// Production UI, synthetic bridge. Requires preinstalled Playwright + Chromium.
// The 2x cases cover CSS zoom and an equivalent reduced layout viewport,
// not OS scaling, browser chrome, Tauri or the native transport.
const {createServer} = require('node:http')
const {join,extname} = require('node:path')
const fs = require('node:fs')
const assert = require('node:assert/strict')
const {chromium} = require('playwright')

function fixture({workspace,release,path}) {
  const base={protocol:1,workspace,generation:'layout',subscribe:()=>()=>{}}
  const scope={workspace,release}
  const rule_version='triai/1'
  const honey_id='h'.repeat(100)
  const rows={R01:['1','333','555'],R48:['9','3','4'],R64:['9','13','14'],R76:['3','42','1']}
  window.triAI={...base,cancel:async()=>{},async send({id,op,args}) {
    const result={...scope}
    if(op==='context') Object.assign(result,{rule_version,targets:['7'],changes:['9'],snapshots:['3']})
    else if(op==='query') result.result={op:'select',rows:[rows[args.request.relation]],next_cursor:null}
    else if(op==='explain') Object.assign(result,{rule_version,result:{
      view:'summary',member:true,honey_id,relation:'R11',args:['1','2','3'],
    }})
    else {
      const row={
        search:{entity:'13',kind:'function',label:path,score:1,source:'exact'},
        references:{reference:'14',honey_id},
        impact:{old_use:'21',honey_id},
        calls:{caller:'13',callee:'21',site:'14',honey_id},
      }[op]
      if(!row) throw Error('Unexpected read')
      Object.assign(result,{items:[row],coverage:'complete',next_cursor:null})
    }
    return {id,result}
  }}
  const repository='r'.repeat(120)
  window.triAIRepositories={...base,repositories:['short',repository],async send({id,args}) {
    if(args.action!=='status') throw Error('Unexpected mutation')
    return {id,result:{
      workspace,repository:args.repository,revision:'1',enabled:true,paused:false,interval_seconds:60,
      running:false,manual_pending:false,last_success:'1700000000',next_sync:'1700000060',failure:null,
      default_tracking:'main',branches:[{tracking:'main',selection:{branch:'feature/'+path},
        profile:'default',dependencies:'lock',generation:'1',remote_commit:'b'.repeat(40),
        published_commit:'a'.repeat(40),release,missing:false,last_success:'1700000000',failure:null}],
    }}
  }}
}

function measure() {
  const doc=document.documentElement
  const issues=[]
  const boxes={}
  for (const selector of ['body','main','main > header','main > section','.page-nav','.workspace-table']) {
    for(const node of document.querySelectorAll(selector)) {
      const {left,right}=node.getBoundingClientRect()
      ;(boxes[selector]??=[]).push({left,right,width:node.clientWidth,scroll:node.scrollWidth})
      if(left < -1 || right>innerWidth+1) issues.push(selector+' outside viewport')
      if(!node.matches('.workspace-table,.page-nav') && node.scrollWidth>node.clientWidth+1)
        issues.push(selector+' overflow')
    }
  }
  const controls=document.querySelectorAll('main :is(button,input,select)')
  for (const [i,node] of controls.entries()) {
    const rect=node.getBoundingClientRect()
    if(!rect.width||!rect.height) issues.push('hidden control '+i)
    if(!node.closest('.workspace-table,.page-nav') && (rect.left< -1||rect.right>innerWidth+1))
      issues.push('control outside viewport '+i)
    if(node.matches('button') && node.scrollWidth>node.clientWidth+1) issues.push('button text clipped '+i)
  }
  return {width:innerWidth,height:innerHeight,zoom:Number(getComputedStyle(doc).zoom),
    boxes,controls:controls.length,issues,active:document.querySelector('.page-nav [aria-current]')?.textContent}
}

async function run() {
  assert(process.argv[2]&&process.argv[3],'Provide production dist and output directory')
  const root=fs.realpathSync(process.argv[2])
  const manifest=JSON.parse(fs.readFileSync(join(root,'.vite','manifest.json'),'utf8'))
  assert(Object.keys(manifest).some(k=>k.endsWith('/App.tsx')) &&
    !Object.keys(manifest).some(k=>k.endsWith('SampleApp.tsx')),'Expected production dist')
  const out=process.argv[3]
  fs.mkdirSync(out,{recursive:true})
  const types={'.js':'text/javascript','.html':'text/html; charset=utf-8','.css':'text/css'}
  const server=createServer((req,res)=>{
    const file=req.url==='/'?'/index.html':req.url
    if(!/^\/(?:index\.html|assets\/[a-zA-Z0-9_.-]+\.(?:js|css))$/.test(file)){
      res.writeHead(404);res.end();return
    }
    fs.readFile(join(root,file),(error,bytes)=>{
      if(error){res.writeHead(404);res.end();return}
      res.writeHead(200,{'Content-Type':types[extname(file)]});res.end(bytes)
    })
  })
  const browser=await chromium.launch(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{})
  const log={host:'production-ui-synthetic-bridge',engine:browser.version(),steps:[],errors:[]}
  const scope={workspace:'w'.repeat(100),release:'v'.repeat(100)}
  const path='src/modules/'+'dispatch'.repeat(40)+'/handler.rs'
  const page=await browser.newPage({viewport:{width:1440,height:960},reducedMotion:'reduce'})
  page.setDefaultTimeout(8000)
  page.on('pageerror',error=>log.errors.push(error.message))
  const button=name=>page.getByRole('button',{name,exact:true})
  let stage='init'
  try {
    await new Promise((done,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',done)})
    const origin='http://127.0.0.1:'+server.address().port
    await page.route('**/*',r=>new URL(r.request().url()).origin===origin?r.continue():r.abort())
    await page.addInitScript(fixture,{...scope,path})
    const screens=[
      ['overview','搜索代码'],['repositories','添加跟踪'],['search','查找引用'],
      ['knowledge','查看调用','13'],['calls','继续追踪','13'],['impact','原使用点 21','9'],
      ['compare','查看影响','9'],['review','查看差异','9'],['tasks','完成无结果'],
      ['honey','关系成立','h'.repeat(100)],['integrations','复制模板'],['settings','阅读偏好'],
    ]
    for(const [route,ready,selection] of screens) {
      stage=route
      const hash='#/'+route+'?'+new URLSearchParams(selection?{...scope,selection}:scope)
      await page.goto(origin+'/'+hash)
      if(route==='search'){
        await page.getByLabel('检索内容').fill(path)
        await button('精确搜索').click()
      }
      await page.getByText(ready,{exact:true}).first().waitFor()
      if(route==='repositories'){
        await page.getByLabel('管理仓库').selectOption('r'.repeat(120))
        await page.getByRole('table',{name:'锁定修订'}).waitFor()
        await page.getByRole('table',{name:'分支同步状态'}).waitFor()
      }
      if(route==='knowledge') await page.getByText('引用 14',{exact:true}).waitFor()
      const title=(await page.locator('main h1').textContent()).trim()
      for(const [kind,width,height,zoom] of [
        ['wide',1440,960,1],['narrow',820,560,1],['css-200',820,560,2],
        ['reflow',410,280,1],['restored',1440,960,1],
      ]){
        stage=route+'-'+kind
        await page.setViewportSize({width,height})
        await page.evaluate(async scale=>{
          document.documentElement.style.zoom=String(scale)
          window.scrollTo(0,0)
          await document.fonts.ready
          await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))
        },zoom)
        const result=await page.evaluate(measure)
        log.steps.push({stage,...result})
        await page.screenshot({path:join(out,stage+'.png'),fullPage:true})
        assert.deepEqual([result.width,result.height,result.zoom,result.active],[width,height,zoom,title],stage)
        assert.deepEqual(result.issues,[],stage+': '+result.issues.join(', '))
        assert.equal(new URL(page.url()).hash,hash)
        if(route==='impact') assert.equal(await button('变更 9').getAttribute('aria-pressed'),'true')
        if(route==='search'){
          assert.equal(await page.getByLabel('检索内容').inputValue(),path)
          await button('查找引用').click({trial:true})
        }
        if(route==='repositories'){
          assert.equal(await page.getByLabel('管理仓库').inputValue(),'r'.repeat(120))
          await button('重绑 main').click()
          assert.equal(await page.getByLabel('分支短名',{exact:true}).inputValue(),'feature/'+path)
          await button('放弃编辑').click()
        }
      }
    }
    assert.deepEqual(log.errors,[])
    console.log('Production UI layout checks:',log.steps.length)
  }catch(error){
    log.failure={stage,message:error.message}
    await page.screenshot({path:join(out,'failure.png'),fullPage:true}).catch(()=>{})
    throw error
  }finally{
    fs.writeFileSync(join(out,'responsive.json'),JSON.stringify(log,null,2))
    await browser.close()
    server.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
