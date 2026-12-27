// Remote only. Uses a provisioned Playwright + Chromium. No browser download.
const {chromium}=require('playwright')
const {resolve}=require('node:path')
const {writeFileSync}=require('node:fs')
const assert=require('node:assert/strict')

async function main() {
  if (!process.argv[2]) throw Error('Provide a JSON output path')
  const {createServer}=await import('vite')
  const server=await createServer({root:resolve(__dirname,'../../../..'),
    server:{port:0,host:'127.0.0.1',strictPort:true},logLevel:'error'})
  let browser
  const report={engine:'',render:'vite-dev',steps:[],complete:false}
  try {
    await server.listen()
    const port=server.httpServer.address().port
    const url='http://127.0.0.1:'+port+'/src/pages/tests/denseReading/index.html?'
    browser=await chromium.launch(process.env.CHROMIUM_PATH ? {executablePath:process.env.CHROMIUM_PATH}:{})
    report.engine=browser.version()
    const page=await browser.newPage({viewport:{width:1200,height:860},reducedMotion:'reduce'})
    page.setDefaultTimeout(15000)
    const frame=label=>page.locator('[aria-label="'+label+'"]')
    const button=name=>page.getByRole('button',{name,exact:true})
    const start=()=>page.evaluate(()=>performance.now())
    async function measure(view,phase,size,selector,t0) {
      const stats=await page.evaluate(async ({selector,t0})=>{
        await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))
        const ms=performance.now()-(t0??performance.getEntriesByName('reader-start')[0].startTime)
        const rows=[...document.querySelectorAll(selector)]
        return {ms,mounted:rows.length,first:rows.at(0)?.textContent.slice(0,48),last:rows.at(-1)?.textContent.slice(0,48)}
      },{selector,t0})
      report.steps.push({view,phase,size,...stats})
      assert(stats.mounted>0 && stats.mounted<=32)
      return stats
    }
    async function scroll(label,end) {
      await frame(label).evaluate((node,end)=>{node.scrollTop=end?node.scrollHeight:0},end)
    }
    await page.goto(url+'events')
    await page.locator('.time-event').first().waitFor()
    assert.match((await measure('events','first',8192,'.time-event')).first,/e0 ·/)
    let t=await start()
    await scroll('事件泳道',true)
    const last=page.locator('.time-event').filter({hasText:'e8191 ·'})
    await last.waitFor()
    assert.match((await measure('events','scroll',8192,'.time-event',t)).last,/e8191 ·/)
    await last.click()
    await scroll('事件泳道',false)
    await last.waitFor({state:'detached'})
    await scroll('事件泳道',true)
    await last.waitFor()
    assert.equal(await last.getAttribute('aria-pressed'),'true')

    await page.goto(url+'matrix')
    await page.getByText('api-0',{exact:true}).waitFor()
    await measure('matrix','first',8192,'tbody tr')
    t=await start()
    await page.getByLabel('仅看变更').check()
    await page.getByText('api-0',{exact:true}).waitFor({state:'detached'})
    assert.match((await measure('matrix','filter',4096,'tbody tr',t)).first,/^api-1/)
    t=await start()
    await button('交换版本').click()
    await page.getByText('candidate-1',{exact:true}).waitFor()
    await measure('matrix','swap',4096,'tbody tr',t)
    await scroll('差异阅读区',true)
    await page.getByText('api-8191',{exact:true}).waitFor()

    await page.goto(url+'calls')
    const selector='[aria-label="调用列表 root"] > ul > li[aria-posinset]'
    await page.locator(selector).first().waitFor()
    await measure('calls','first',64,selector)
    for (let i=1;i<6;i++) await button('更多调用').click()
    await page.locator('li[aria-setsize="384"]').first().waitFor()
    await scroll('调用列表 root',true)
    await button('展开 f383').waitFor()
    t=await start()
    for (let depth=0;depth<10;depth++) await button('展开 f383'+'.child'.repeat(depth)).click()
    await button('展开 f383'+'.child'.repeat(10)).waitFor()
    await measure('calls','expand-10',384,selector,t)
    report.complete=true
  } finally {
    await browser?.close()
    await server.close()
    writeFileSync(process.argv[2],JSON.stringify(report,null,2)+'\n')
  }
}
main().catch(error=>{console.error(error);process.exitCode=1})
