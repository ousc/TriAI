// Remote Chromium only. Requires provisioned Playwright and Chromium, never downloads.
// node apps/desktop/e2e/browser.cjs apps/desktop/node_modules/.cache/triai-sample <artifact-directory>
const {createServer} = require('node:http')
const {resolve,join,extname} = require('node:path')
const fs = require('node:fs')
const assert = require('node:assert/strict')
const {chromium} = require('playwright')

async function run() {
  if (!process.argv[2] || !process.argv[3]) throw Error('Provide a built sample and output directory')
  const root = fs.realpathSync(process.argv[2])
  const out = resolve(process.argv[3])
  const manifest = JSON.parse(fs.readFileSync(join(root,'.vite','manifest.json'),'utf8'))
  if (!Object.keys(manifest).some(key=>key.endsWith('SampleApp.tsx'))) throw Error('Expected an isolated sample build')
  fs.mkdirSync(out,{recursive:true})
  const types={'.js':'text/javascript','.html':'text/html; charset=utf-8','.css':'text/css'}
  const server = createServer((req,res)=>{
    const path = new URL(req.url,'http://127.0.0.1').pathname
    const file = path==='/'?'/index.html':path
    if (!/^\/(?:index\.html|assets\/[a-zA-Z0-9_\-.]+\.(?:js|css))$/.test(file)){
      res.writeHead(404);res.end();return
    }
    fs.readFile(join(root,file),(error,bytes)=>{
      if (error) {res.writeHead(404);res.end();return}
      res.writeHead(200,{'Content-Type':types[extname(file)]})
      res.end(bytes)
    })
  })
  const browser = await chromium.launch(process.env.CHROMIUM_PATH ? {executablePath:process.env.CHROMIUM_PATH} : {})
  let step='startup'
  const trace={host:'browser-sample',engine:browser.version(),steps:[]}
  const page = await browser.newPage({viewport:{width:1440,height:960},reducedMotion:'reduce'})
  page.setDefaultTimeout(12000)
  const cdp = await page.context().newCDPSession(page)
  const button = (name)=>page.getByRole('button',{name,exact:true})
  const nav = name=>page.getByRole('navigation',{name:'工作区功能'}).getByRole('button',{name,exact:true}).click()
  async function save(name) {
    step=name
    const metrics=await page.evaluate(()=>({
      width:document.documentElement.clientWidth, content:document.documentElement.scrollWidth,
      zoom:getComputedStyle(document.documentElement).zoom, focused:document.activeElement.tagName,
      selection:document.querySelector('[aria-pressed=true]')?.textContent,
    }))
    trace.steps.push({name,...metrics})
    await page.screenshot({path:join(out,name+'.png'),fullPage:true})
    assert(metrics.content<=metrics.width+1,'viewport overflow')
    const {nodes}=await cdp.send('Accessibility.getFullAXTree')
    // Capture only roles and safe state fields, no code, paths, links or inputs.
    const entries = nodes.filter(n=>!n.ignored).map(n=>({
      role:n.role?.value, named:Boolean(n.name?.value),
      states:(n.properties||[]).filter(p=>['expanded','pressed','selected','disabled','live'].includes(p.name))
        .map(p=>[p.name,p.value.value]),
    }))
    fs.writeFileSync(join(out,name+'.ax.json'),JSON.stringify(entries))
    assert(entries.some(n=>n.role==='main'&&n.named),'missing named main landmark')
  }
  try {
    await new Promise((done,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',done)})
    const base='http://127.0.0.1:'+server.address().port+'/'
    const scope='?workspace=fixture&release=38ac91f'
    step='registration'
    await page.goto(base+'?scenario=empty#/overview')
    await page.getByText('尚未发布首个版本').waitFor()
    await save('01-empty')
    await button('添加仓库').click()
    await page.getByText('尚未绑定仓库。').waitFor()
    for (const repository of ['messenger','event-bus']) {
      await button('添加仓库').click()
      await page.getByRole('heading',{name:repository}).waitFor()
    }
    await button('构建首个发布').click()
    await page.getByText('当前可查发布').waitFor()
    await save('02-published')
    step='narrow and zoom'
    await nav('知识库')
    await page.getByRole('button',{name:/fn receive/}).click()
    const selection=page.locator('.knowledge-grid [aria-pressed=true]')
    const name=await selection.innerText()
    await save('03-wide')
    await page.setViewportSize({width:430,height:820})
    await save('04-narrow')
    await page.setViewportSize({width:1280,height:900})
    // Explicit CSS zoom. This does not claim to verify native OS scaling.
    await page.evaluate(()=>document.documentElement.style.zoom='200%')
    await save('05-css-zoom')
    await page.evaluate(()=>document.documentElement.style.removeProperty('zoom'))
    assert.equal(await selection.innerText(),name)
    await save('06-restored')
    step='long-path'
    await page.goto(base+'?scenario=long#/repositories'+scope)
    await page.setViewportSize({width:420,height:820})
    await button('解除绑定 messenger').waitFor()
    await save('07-long-path')
    await button('解除绑定 messenger').click()
    await button('取消').click()
    step='recovery'
    await page.setViewportSize({width:1120,height:850})
    await page.goto(base+'?scenario=offline#/overview?workspace=fixture&release=c41b02e')
    await button('重试').waitFor()
    await save('08-unavailable')
    await button('重试').click()
    await button('切换至新发布').click()
    await page.getByText('当前可查发布').waitFor()
    assert(page.url().endsWith('release=38ac91f'))
    await save('09-switch')
    await nav('搜索')
    await page.getByLabel('来源',{exact:true}).selectOption('code')
    await page.getByRole('searchbox').fill('fn')
    await button('加载更多').click()
    await page.getByRole('button',{name:/定位片段/}).nth(6).waitFor()
    await save('10-cursor')
    await nav('设置')
    await button('撤销工作区授权').click()
    await button('确认撤销').click()
    await page.getByText('工作区授权已撤销。').waitFor()
    await save('11-revoked')
    trace.passed=true
  } catch (error) {
    trace.failed=step
    await page.screenshot({path:join(out,'failed.png')}).catch(()=>{})
    throw error
  } finally {
    fs.writeFileSync(join(out,'browser.json'),JSON.stringify(trace,null,2))
    await browser.close()
    server.close()
  }
}
run().catch(error=>{console.error(error.message);process.exitCode=1})
