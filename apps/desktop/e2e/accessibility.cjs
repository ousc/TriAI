// Remote Chromium only. Preinstalled Playwright, no native host or AT speech.
// node apps/desktop/e2e/accessibility.cjs apps/desktop/dist apps/desktop/node_modules/.cache/triai-sample <out>
const fs=require('node:fs')
const {join}=require('node:path')
const assert=require('node:assert/strict')
const {chromium}=require('playwright')

function simulatedReader(){
  if(location.pathname!=='/prod/') return
  const scope={workspace:'fixture',release:'38ac91f'}
  let attempt=0
  const listeners=new Set()
  window.revoke=()=>listeners.forEach(fn=>fn('revoked'))
  window.triAI={protocol:1,workspace:scope.workspace,generation:'ax',
    subscribe(fn){listeners.add(fn);return ()=>listeners.delete(fn)},
    cancel:async()=>{},
    async send({id,op,args}){
      if(op==='context') return {id,result:{...scope,rule_version:'triai/1',targets:['7'],changes:['9'],snapshots:['3']}}
      const result={...scope,coverage:'complete',next_cursor:null}
      if(op==='impact') return {id,result:{...result,items:[{old_use:'21',honey_id:'impact'}]}}
      if(op!=='search') throw Error('Unexpected operation')
      if(++attempt===1) return new Promise(done=>{window.rejectRead=()=>done({id,error:'BUSY'})})
      const repeated=args.cursor==='repeat'
      const second=args.cursor==='second'
      return {id,result:{...result,next_cursor:second?null:repeated?'second':'repeat',
        items:[{entity:second?'14':'13',kind:'function',label:second?'dispatch':'publish',source:'exact',score:1}]}}
    }}
}

async function run(){
  const [prod,sample,out]=process.argv.slice(2)
  assert(prod&&sample&&out,'Supply production, sample and output directories')
  for(const [dir,entry] of [[prod,'/App.tsx'],[sample,'/SampleApp.tsx']]){
    const manifest=JSON.parse(fs.readFileSync(join(dir,'.vite/manifest.json'),'utf8'))
    assert(Object.keys(manifest).some(k=>k.endsWith(entry)),'Wrong build: '+entry)
  }
  fs.mkdirSync(out,{recursive:true})
  const browser=await chromium.launch(process.env.CHROMIUM_PATH?{executablePath:process.env.CHROMIUM_PATH}:{})
  const log={engine:browser.version(),transport:'simulated',speech:false,errors:[],steps:[]}
  let step='init'
  try{
    const page=await browser.newPage({reducedMotion:'reduce',serviceWorkers:'block'})
    page.setDefaultTimeout(8000)
    page.on('pageerror',e=>log.errors.push(e.message))
    const base='http://127.0.0.1'
    await page.route('**/*',r=>{
      const url=new URL(r.request().url())
      const m=/^\/(prod|sample)\/(assets\/[a-zA-Z0-9_.-]+\.(?:js|css))?$/.exec(url.pathname)
      if(url.origin!==base||!m) return r.abort()
      return r.fulfill({path:join(m[1]==='prod'?prod:sample,m[2]||'index.html')})
    })
    await page.addInitScript(simulatedReader)
    const cdp=await page.context().newCDPSession(page)
    await cdp.send('Accessibility.enable')
    const button=name=>page.getByRole('button',{name,exact:true})
    const scope='?workspace=fixture&release=38ac91f'
    const prop=(node,key)=>node?.props[key]
    const has=(nodes,role,name)=>nodes.find(n=>n.role===role&&n.name===name)
    async function tree(name,title){
      step=name
      await page.getByRole('heading',{level:1,name:title,exact:true}).waitFor()
      await page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done))))
      const {nodes}=await cdp.send('Accessibility.getFullAXTree')
      // Only synthetic content from the two isolated, network-blocked pages.
      const ax=nodes.filter(n=>!n.ignored).map(n=>({
        id:n.nodeId,parent:n.parentId,role:n.role?.value,name:n.name?.value,
        props:Object.fromEntries((n.properties||[]).filter(p=>[
          'live','atomic','expanded','pressed','selected','focused','disabled','level','focusable',
        ].includes(p.name)).map(p=>[p.name,p.value?.value])),
      }))
      fs.writeFileSync(join(out,name+'.ax.json'),JSON.stringify(ax,null,2))
      assert(has(ax,'navigation','工作区功能')&&has(ax,'main',title),name+' landmarks')
      assert.equal(prop(has(ax,'heading',title),'level'),1)
      const current=page.locator('.page-nav [aria-current=page]')
      assert.equal(await current.count(),1)
      assert.equal(await current.innerText(),title)
      assert(!ax.some(n=>n.role==='button'&&!n.name),name+' unnamed button')
      log.steps.push(name)
      return ax
    }
    function live(ax,text,politeness,role){
      let item=has(ax,'StaticText',text)
      assert(item,'missing exposed text '+text)
      while(item&&!(prop(item,'live')===politeness&&(!role||item.role===role))){
        item=ax.find(n=>n.id===item.parent)
      }
      assert(item,'missing '+politeness+' announcement for '+text)
      assert.equal(String(prop(item,'atomic')),'true')
    }
    await page.goto(base+'/prod/#/search'+scope)
    const input=page.getByRole('searchbox',{name:'检索内容'})
    await input.fill('dispatch')
    await input.press('Enter')
    await button('取消读取').waitFor()
    let ax=await tree('01-loading','搜索')
    assert(has(ax,'search','代码检索'))
    live(ax,'正在读取…','polite','status')
    live(ax,'已打开搜索','polite')
    await page.evaluate(()=>window.rejectRead())
    await button('重试').waitFor()
    ax=await tree('02-error','搜索')
    live(ax,'本机服务繁忙。','assertive','alert')
    assert(!has(ax,'button','取消读取'))
    await button('重试').press('Enter')
    const first='查询结果已显示 1 条'
    await page.getByText(first,{exact:true}).waitFor({state:'attached'})
    ax=await tree('03-recovered','搜索')
    live(ax,first,'polite')
    assert(!ax.some(n=>n.role==='alert'))
    await page.getByText(first,{exact:true}).evaluate(el=>{
      window.countNode=el
      window.updates=0
      const observer=new MutationObserver(records=>{window.updates+=records.length})
      observer.observe(el,{childList:true,characterData:true,subtree:true})
    })
    await button('加载更多').press('Enter')
    ax=await tree('04-repeated','搜索')
    live(ax,first,'polite')
    assert(await page.evaluate(()=>window.countNode.isConnected&&window.updates===0),'repeated announcement')
    await button('加载更多').press('Enter')
    const second='查询结果已显示 2 条'
    await page.getByText(second,{exact:true}).waitFor({state:'attached'})
    ax=await tree('05-extended','搜索')
    live(ax,second,'polite')
    assert.equal(await page.evaluate(()=>window.updates),1)
    await button('影响分析').press('Enter')
    await button('变更 9').press('Space')
    await page.getByText('原使用点 21').waitFor()
    ax=await tree('06-selected','影响分析')
    assert.equal(String(prop(has(ax,'button','变更 9'),'pressed')),'true')
    live(ax,'已打开影响分析','polite')
    step='07-revoked'
    await page.evaluate(()=>window.revoke())
    await page.getByRole('alert').waitFor()
    const revoked=(await cdp.send('Accessibility.getFullAXTree')).nodes.filter(n=>!n.ignored)
    fs.writeFileSync(join(out,step+'.ax.json'),JSON.stringify(revoked.map(n=>({role:n.role?.value,name:n.name?.value})),null,2))
    assert(!revoked.some(n=>n.role?.value==='button'||n.name?.value==='原使用点 21'))
    assert(revoked.some(n=>n.role?.value==='alert'))
    log.steps.push('07-revoked')
    step='sample'
    await page.goto(base+'/sample/#/calls'+scope)
    await page.locator('li button[data-call-path]').first().press('Enter')
    const alt='按文本读取事件'
    await button(alt).press('Enter')
    const region=page.getByRole('region',{name:alt})
    const row=region.getByRole('button').first()
    await row.press('Enter')
    const rowName=(await row.innerText()).replace(/\s+/g,' ').trim()
    ax=await tree('08-event-text','调用层级')
    assert(has(ax,'region',alt))
    assert.equal(String(prop(has(ax,'button',alt),'expanded')),'true')
    assert.equal(String(prop(has(ax,'button',rowName),'pressed')),'true')
    assert.equal(await page.locator('.time-event[aria-pressed=true]').count(),1)
    const removed=await row.elementHandle()
    await button(alt).press('Enter')
    await region.waitFor({state:'detached'})
    await page.keyboard.press('Tab')
    ax=await tree('09-collapsed','调用层级')
    assert.equal(String(prop(has(ax,'button',alt),'expanded')),'false')
    assert(!has(ax,'region',alt)&&!has(ax,'button',rowName))
    assert(await removed.evaluate(el=>!el.isConnected&&document.activeElement!==el))
    assert.deepEqual(log.errors,[])
    console.log('Accessibility tree checks:',log.steps.length)
  }catch(error){
    log.failure={step,message:error.message}
    throw error
  }finally{
    fs.writeFileSync(join(out,'accessibility.json'),JSON.stringify(log,null,2))
    await browser.close()
  }
}
run().catch(error=>{console.error(error);process.exitCode=1})
