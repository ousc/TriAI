// Run against dev:web with Playwright installed. Intercept the repository
// endpoints in a fresh context so the host library stays untouched.
const {chromium, webkit} = require('playwright')
const assert = require('node:assert/strict')
const {createHash} = require('node:crypto')
const source = Array.from({length:150},(_,i)=>'const item'+i+' = "'+'a'.repeat(250)+'";').join('\n')
const files = {'config.json':'{"title": "Example", "enabled": true}', 'source.ts':source, 'README.md':'Guide\n\n```\n'+'example\n'.repeat(90)+'```\n'}
files['formulas.md'] = 'Inline $x^2$\n\n$$\n\\frac{a}{b}\n$$\n\n```json\n'+files['config.json']+'\n```\n'
for (const name of ['CMakeLists.txt', 'tools.cmake', 'options.cmake.in'])
  files[name] = '# comment\nset(MODULE_NAME "demo")\nadd_subdirectory(native)'
files['diagram.md'] = '```mermaid\nflowchart LR\n  Left --> Right\n```'
const commit = createHash('sha1').update(JSON.stringify(files)).digest('hex')
const pin = {name:'Scroll fixture', branch:'main', commit}

async function scroll(page, root, selector, horizontal=false) {
  const pane=page.locator(root+' .pages')
  await pane.locator(selector).first().waitFor().catch(async error=>{
    console.error((await page.locator('body').innerText()).slice(0,450))
    throw error
  })
  const box=await pane.boundingBox()
  assert.ok(box.height>80 && box.height<page.viewportSize().height)
  const x=box.x+box.width/3, y=box.y+box.height/2
  await page.mouse.move(x,y)
  assert.ok(await page.evaluate(({x,y})=>!!document.elementFromPoint(x,y)?.closest('pre'),{x,y}))
  const offsets=async()=>pane.evaluate(el=>[el.scrollLeft,el.scrollTop])
  async function wheel(dx,dy) {
    const before=await offsets()
    await page.mouse.wheel(dx,dy)
    await page.waitForFunction(({root,before,dx,dy})=>{
      const el=document.querySelector(root+' .pages')
      return dx ? (el.scrollLeft-before[0])*dx>0 : (el.scrollTop-before[1])*dy>0
    },{root,before,dx,dy},{timeout:10000})
    await page.waitForTimeout(200)
    return offsets()
  }
  const down=await wheel(0,300)
  const across=horizontal ? await wheel(160,0) : null
  const up=await wheel(0,-120)
  console.log(root,selector,{down,across,up})
}

async function test(engine) {
  const browser=await engine.launch(engine===chromium&&process.env.CHROMIUM_PATH ?
    {executablePath:process.env.CHROMIUM_PATH}:{})
  try {
    const page=await browser.newPage({viewport:{width:1380,height:780}})
    page.setDefaultTimeout(120000)
    page.on('pageerror',err=>console.error(err.message))
    await page.route('**/__triai/*',route=>{
      const request=route.request(), op=request.url().split('/').at(-1)
      const path=request.postDataJSON()?.path
      if(op==='source')console.log('read',path)
      const result=op==='local' ? [{name:pin.name,branches:[{name:pin.branch,commit}]}] :
        op==='source' ? {commit,files:Object.keys(files),path,body:files[path]} : []
      return route.fulfill({json:{result}})
    })
    await page.goto('http://127.0.0.1:5178/',{waitUntil:'commit'})
    await page.getByRole('button',{name:'浏览源码 '+pin.name}).click()
    console.log('repository opened')
    const tree=page.locator('.repo-atlas .source-tree-scroll')
    await tree.getByText('README.md',{exact:true}).click()
    await scroll(page,'.repo-atlas','.markdown pre')
    await tree.getByText('formulas.md',{exact:true}).click()
    await page.waitForSelector('.markdown math mfrac')
    assert.equal(await page.locator('.markdown math msup').count(),1)
    assert.equal(await page.locator('.markdown math').allTextContents().then(a=>a.join('')), 'x2ab')
    await page.waitForSelector('.markdown pre code [style]')
    await tree.getByText('config.json',{exact:true}).click()
    await page.waitForSelector('.rawdoc [data-source-text] [style]')
    const colors = await page.locator('.rawdoc [data-source-text] [style]').evaluateAll(nodes => nodes.map(n=>getComputedStyle(n).color))
    assert.ok(new Set(colors).size>=2)
    assert.equal(await page.locator('.rawdoc [data-source-text]').first().textContent(),files['config.json'])
    for (const name of ['CMakeLists.txt','tools.cmake','options.cmake.in']) {
      await tree.getByText(name,{exact:true}).click()
      await page.waitForSelector('.rawdoc [data-line="3"] [style]')
      assert.equal(await page.locator('.rawdoc [data-line="3"] [style]').first().textContent(),'add_subdirectory')
      assert.equal((await page.locator('.rawdoc [data-source-text]').allTextContents()).join('\n'),files[name])
    }
    await tree.getByText('diagram.md',{exact:true}).click()
    await page.waitForFunction(()=>document.querySelector('.markdown img[alt="Mermaid"]')?.naturalWidth > 0)
    await tree.getByText('source.ts',{exact:true}).click()
    await scroll(page,'.repo-atlas','.rawdoc [data-line="150"]',true)
    // The modal viewer is a separate product entry point. Mount its trigger
    // with the same Vite React instance rather than imitating dialog CSS.
    await page.evaluate(async pin=>{
      const dependency=key=>import(performance.getEntriesByType('resource')
        .find(e=>new URL(e.name).pathname.endsWith('/'+key+'.js')).name)
      const [{default:React},{default:client},{SourceButton}]=await Promise.all([
        dependency('react'),dependency('react-dom_client'),import('/src/pages/documents/Source.tsx')])
      const host=document.body.appendChild(document.createElement('div'))
      host.style.cssText='position:fixed;inset:80px auto auto 64px;z-index:999'
      host.id='reader-trigger'
      client.createRoot(host).render(React.createElement(SourceButton,pin))
    },pin)
    await page.locator('#reader-trigger button').press('Enter')
    await page.locator('.workspace-dialog.git-source .source-tree-scroll').getByText('source.ts',{exact:true}).click()
    await scroll(page,'.workspace-dialog.git-source','.rawdoc [data-line="150"]')
  } finally {await browser.close()}
}
test(process.argv[2]==='webkit'?webkit:chromium).catch(e=>{console.error(e);process.exitCode=1})
