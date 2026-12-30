const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const vm = require('node:vm')
const source = fs.readFileSync(__dirname + '/../src/bridge.js', 'utf8')
const setupSource = fs.readFileSync(__dirname + '/../src/setup-bridge.js', 'utf8')
const grant = {packaged:true, protocol:1, workspace:'workspace', generation:'generation'}
const frame = {id:'1', op:'context', args:{workspace:'workspace'}}
function setupWindow(invoke, href='tauri://localhost/', child=false, extra={}, build=false, open=false, managed=false) {
  const window=Object.assign(new EventTarget(),{location:{href},__TAURI_INTERNALS__:{invoke},
    navigator:{userActivation:{isActive:true}}},extra)
  window.top=child?{}:window
  const script = setupSource.replace('false/*BUILD_ENABLED*/',String(build))
    .replace('false/*OPEN_ENABLED*/',String(open))
    .replace('false/*FRESH_SELECTION*/',String(managed))
  vm.runInNewContext(script,{URL,window,TextEncoder})
  return window
}
test('setup is exclusive to the top-level packaged entry without a reader or manager',()=>{
  for(const url of ['file:///index.html','http://127.0.0.1:5173/','https://example.org/',
    'tauri://localhost/index.html?x=1','tauri://localhost/assets/entry.js','tauri://x@localhost/']) {
    assert.equal(setupWindow(null,url).triAISetup,undefined)
  }
  assert.equal(setupWindow(null,undefined,true).triAISetup,undefined)
  for(const extra of [{triAI:{}},{triAIRepositories:{}}]){
    assert.equal(setupWindow(null,undefined,false,extra).triAISetup,undefined)
  }
  for(const url of ['tauri://localhost','http://tauri.localhost/','https://tauri.localhost/index.html#/setup']){
    const window=setupWindow(null,url)
    assert.ok(Object.isFrozen(window.triAISetup))
    assert.deepEqual(Object.keys(window.triAISetup).sort(),['clear','importGit','pick','pickMany','save','saved','scan'])
    assert.equal(window.triAI,undefined)
    assert.equal(window.triAIRepositories,undefined)
  }
  assert.equal(management(null).triAISetup,undefined)
})

test('scanning selects one native parent without accepting a path from the page', async()=>{
  const calls=[]
  const window=setupWindow((command,args)=>{
    calls.push([command,{...args}])
    throw 'NO_REPOSITORIES'
  })
  await assert.rejects(window.triAISetup.scan('/tmp'),{message:'BAD_FRAME'})
  await assert.rejects(window.triAISetup.scan(),{message:'NO_REPOSITORIES'})
  assert.deepEqual(calls,[['triai_setup_pick',{scan:true}]])
})

function buildWindow(invoke) {
  return setupWindow(invoke,undefined,false,{},true)
}

test('only the enabled primary setup entry exposes a parameterless build',async()=>{
  const calls=[]
  const invoke=(cmd,args)=>{
    calls.push([cmd,Object.keys(args)])
    return {files:2,spans:0}
  }
  const forged=setupWindow(invoke,undefined,false,{buildEnabled:true,TRIAI_INITIAL_HOST:'untrusted'})
  assert.equal('build' in forged.triAISetup,false)
  for(const [url,child,extra] of [['https://external.invalid/',false,{}],[undefined,true,{}],
    [undefined,false,{triAI:{}}],[undefined,false,{triAIRepositories:{}}]]){
    assert.equal(setupWindow(invoke,url,child,extra,true).triAISetup,undefined)
  }
  const window=buildWindow(invoke)
  const api=window.triAISetup
  assert.ok(Object.isFrozen(api))
  assert.deepEqual(Object.keys(api).sort(),['build','clear','importGit','pick','pickMany','save','saved','scan'])
  for(const arg of [undefined,{},'/private/path',{program:'/bin/sh'},['main']]){
    await assert.rejects(api.build(arg),{message:'BAD_FRAME'})
  }
  window.navigator.userActivation.isActive=false
  await assert.rejects(api.build(),{message:'FORBIDDEN'})
  assert.deepEqual(calls,[])
  window.navigator.userActivation.isActive=true
  assert.deepEqual({...await api.build()},{files:2,spans:0})
  assert.deepEqual(calls,[['triai_setup_build',[]]])
})

test('build is exclusive with profile changes and retires on pagehide',async()=>{
  let complete
  const calls=[]
  const window=buildWindow(cmd=>new Promise(done=>{calls.push(cmd);complete=done}))
  const api=window.triAISetup
  const pending=api.build()
  for(const attempt of [api.build,api.clear,api.pick,api.saved,()=>api.save(pins)]){
    await assert.rejects(attempt(),{message:'BUSY'})
  }
  window.dispatchEvent(new Event('pagehide'))
  complete({files:1,spans:1})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(api.build(),{message:'FORBIDDEN'})
  assert.deepEqual(calls,['triai_setup_build'])
})

test('build returns only exact safe counts and redacts unknown errors',async()=>{
  const buildWith=invoke=>buildWindow(invoke).triAISetup.build()
  const good={files:0,spans:Number.MAX_SAFE_INTEGER}
  assert.deepEqual({...await buildWith(()=>good)},good)
  for(const value of [null,true,[],{}, {files:1},{spans:2},{...good,path:'/private/path'}]){
    await assert.rejects(buildWith(()=>value),{message:'BAD_FRAME'})
  }
  for(const field of ['files','spans']){
    for(const bad of [-1,0.1,'2',false,null,NaN,Infinity,Number.MAX_SAFE_INTEGER+1]){
      await assert.rejects(buildWith(()=>({...good,[field]:bad})),{message:'BAD_FRAME'})
    }
  }
  for(const code of ['STALE','BUSY','FORBIDDEN','UNAVAILABLE','BAD_FRAME']){
    await assert.rejects(buildWith(()=>Promise.reject(code)),{message:code})
  }
  for(const detail of ['LIMIT','DUPLICATE','/private/path',new Error('private')]){
    await assert.rejects(buildWith(()=>Promise.reject(detail)),{message:'UNAVAILABLE'})
  }
})

function reopenWindow(invoke) {
  return setupWindow(invoke,undefined,false,{},false,true)
}

test('a host may grant open or build, never both; setup cannot choose a store',async()=>{
  const calls=[]
  const invoke=(cmd,args)=>{
    calls.push([cmd,Object.keys(args)])
    return true
  }
  const forged=setupWindow(invoke,undefined,false,{openEnabled:true,TRIAI_INITIAL_HOST:'untrusted'})
  assert.equal('open' in forged.triAISetup,false)
  assert.equal('open' in buildWindow(invoke).triAISetup,false)
  const conflict=setupWindow(invoke,undefined,false,{},true,true)
  assert.deepEqual(Object.keys(conflict.triAISetup).sort(),['clear','importGit','pick','pickMany','save','saved','scan'])
  for(const [url,child,extra] of [['https://external.invalid/',false,{}],[undefined,true,{}],
    [undefined,false,{triAI:{}}],[undefined,false,{triAIRepositories:{}}]]){
    assert.equal(setupWindow(invoke,url,child,extra,false,true).triAISetup,undefined)
  }
  const window=reopenWindow(invoke)
  const api=window.triAISetup
  assert.ok(Object.isFrozen(api))
  assert.deepEqual(Object.keys(api).sort(),['clear','importGit','open','pick','pickMany','save','saved','scan'])
  for(const arg of [undefined,{},'/private/store',{daemon:'/bin/sh'},{selections:pins}]){
    await assert.rejects(api.open(arg),{message:'BAD_FRAME'})
  }
  window.navigator.userActivation.isActive=false
  await assert.rejects(api.open(),{message:'FORBIDDEN'})
  assert.deepEqual(calls,[])
  window.navigator.userActivation.isActive=true
  assert.equal(await api.open(),true)
  assert.deepEqual(calls,[['triai_setup_open',[]]])
})

test('opening blocks profile changes and a late success cannot restore a retired window',async()=>{
  let finish
  const calls=[]
  const window=reopenWindow(cmd=>new Promise(resolve=>{calls.push(cmd);finish=resolve}))
  const api=window.triAISetup
  const pending=api.open()
  for(const attempt of [api.open,api.clear,api.pick,api.saved,()=>api.save(pins)]){
    await assert.rejects(attempt(),{message:'BUSY'})
  }
  window.dispatchEvent(new Event('pagehide'))
  finish(true)
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(api.open(),{message:'FORBIDDEN'})
  assert.deepEqual(calls,['triai_setup_open'])
})

test('open requires literal true and never forwards launch details or unrelated errors',async()=>{
  const openWith=invoke=>reopenWindow(invoke).triAISetup.open()
  for(const bad of [undefined,null,false,'true',1,{},[true],{files:1,spans:1}]){
    await assert.rejects(openWith(()=>bad),{message:'BAD_FRAME'})
  }
  for(const code of ['STALE','BUSY','FORBIDDEN','UNAVAILABLE','BAD_FRAME']){
    await assert.rejects(openWith(()=>Promise.reject(code)),{message:code})
  }
  for(const detail of ['BAD_REPOSITORY','LIMIT','/private/store',new Error('private')]){
    await assert.rejects(openWith(()=>Promise.reject(detail)),{message:'UNAVAILABLE'})
  }
})

for(const command of ['triai_setup_build','triai_setup_open','triai_position_source']){
test('offline probe requires an ACL denial for '+command,async()=>{
  const probe=fs.readFileSync(__dirname + '/../src/offline-smoke.js','utf8')
  for(const result of ['not allowed','command not found','UNAUTHORIZED',true,{files:1,spans:1}]){
    let load, marker
    const calls=[]
    const location={href:'tauri://localhost/',replace:url=>{marker=new URL(url).pathname}}
    const window={
      addEventListener:(name,handler)=>{if(name==='load')load=handler},
      __TAURI_INTERNALS__:{invoke:(cmd,body)=>{
        if(cmd===command){
          calls.push(JSON.parse(JSON.stringify(body)))
          if(typeof result==='string')return Promise.reject(result)
          return result
        }
        return Promise.reject('not allowed')
      }},
    }
    window.top=window
    vm.runInNewContext('(' + probe + ')(true)',{URL,window,location})
    await load()
    assert.deepEqual(calls,[command==='triai_position_source'
      ? {subject:{workspace:'offline',release:'a',file:'259',entity:'262',honey_id:'a'.repeat(64)}}
      : {}])
    assert.equal(marker,result==='not allowed'?'/__triai_secondary_denied':'/__triai_failed_'+command)
  }
})
}

test('only explicit, parameterless picks and clears can reach setup',async()=>{
  const calls=[]
  const result={name:'atlas',branches:[{name:'feature/api',commit:'a'.repeat(40)}]}
  const window=setupWindow((cmd,args)=>{
    calls.push([cmd,Object.keys(args)])
    return cmd==='triai_setup_clear'?true:calls.length===1?null:result
  })
  const {pick,clear}=window.triAISetup
  assert.equal(calls.length,0)
  await assert.rejects(pick('/tmp/other'),{message:'BAD_FRAME'})
  await assert.rejects(clear({}),{message:'BAD_FRAME'})
  window.navigator.userActivation.isActive=false
  await assert.rejects(pick(),{message:'FORBIDDEN'})
  window.navigator.userActivation.isActive=true
  assert.equal(await pick(),null)
  assert.equal(await pick(),result)
  assert.equal(await clear(),true)
  assert.deepEqual(calls,[['triai_setup_pick',[]],['triai_setup_pick',[]],['triai_setup_clear',[]]])
})

test('setup drops pending work on unload and does not leak paths or raw errors',async()=>{
  let complete
  const window=setupWindow(()=>new Promise(done=>{complete=done}))
  const {pick,clear}=window.triAISetup
  const pending=pick()
  await assert.rejects(pick(),{message:'BUSY'})
  await assert.rejects(clear(),{message:'BUSY'})
  window.dispatchEvent(new Event('pagehide'))
  complete({name:'atlas',branches:[]})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(clear(),{message:'FORBIDDEN'})
  for(const result of [{name:'/private/path',branches:[]},{name:'atlas',path:'/private',branches:[]},
    {name:'atlas',branches:[{name:'main',commit:'X'.repeat(40)}]}]){
    await assert.rejects(setupWindow(()=>result).triAISetup.pick(),{message:'BAD_FRAME'})
  }
  await assert.rejects(setupWindow(()=>Promise.reject('/private/path')).triAISetup.pick(),{message:'UNAVAILABLE'})
  await assert.rejects(setupWindow(()=>Promise.reject('DUPLICATE')).triAISetup.pick(),{message:'DUPLICATE'})
})

const pins=[{branch:'main',commit:'a'.repeat(40)},{branch:'feature/发布',commit:'b'.repeat(64)}]
const receipt={repositories:pins.map((pin,index)=>({...pin,name:index?'lib':'app'}))}

test('setup saves only the ordered pins, restores summaries without activation, and clears explicitly',async()=>{
  const calls=[]
  let saved=null
  const window=setupWindow((command,args)=>{
    calls.push([command,JSON.parse(JSON.stringify(args))])
    if(command==='triai_setup_saved')return saved
    if(command==='triai_setup_save')return saved=receipt
    if(command==='triai_setup_clear'){saved=null;return true}
    throw Error('unexpected picker')
  })
  const api=window.triAISetup
  assert.equal(calls.length,0)
  window.navigator.userActivation.isActive=false
  assert.equal(await api.saved(),null)
  await assert.rejects(api.save(pins),{message:'FORBIDDEN'})
  await assert.rejects(api.clear(),{message:'FORBIDDEN'})
  window.navigator.userActivation.isActive=true
  assert.deepEqual(JSON.parse(JSON.stringify(await api.save(pins))),receipt)
  window.navigator.userActivation.isActive=false
  assert.deepEqual(JSON.parse(JSON.stringify(await api.saved())),receipt)
  window.navigator.userActivation.isActive=true
  assert.equal(await api.clear(),true)
  assert.equal(await api.saved(),null)
  assert.deepEqual(calls,[['triai_setup_saved',{}],['triai_setup_save',{selections:pins}],
    ['triai_setup_saved',{}],['triai_setup_clear',{}],['triai_setup_saved',{}]])
})

test('setup accepts a thousand ordered repository selections in one profile',async()=>{
  const repositories=Array.from({length:1000},(_,i)=>({...pins[0],name:'repo-'+i}))
  const api=setupWindow(()=>({repositories})).triAISetup
  const result=await api.save(repositories.map(()=>pins[0]))
  assert.equal(result.repositories.length,1000)
  assert.equal(result.repositories[999].name,'repo-999')
})

test('setup rejects paths, stray arguments, invalid refs and malformed or reordered receipts',async()=>{
  let calls=0
  const api=setupWindow(()=>{calls++}).triAISetup
  for(const bad of [undefined,null,[],Array(1),
    ...[{path:'/private'},{name:'root'},{branch:'../x'},{branch:'a//b'},{branch:'x\u202e'},
        {branch:'文'.repeat(86)},{commit:'0'.repeat(40)},{commit:'ABC'}].map(patch=>[{...pins[0],...patch}])]){
    await assert.rejects(api.save(bad),{message:'BAD_FRAME'})
  }
  await assert.rejects(api.saved('/private'),{message:'BAD_FRAME'})
  await assert.rejects(api.save(pins,{}),{message:'BAD_FRAME'})
  assert.equal(calls,0)
  for(const result of [{...receipt,path:'/private'},{repositories:[]},
    ...[{device:'1'},{inode:'1'},{path:'/private'},{name:'../x'}].map(patch=>
      ({repositories:[{...receipt.repositories[0],...patch}]}))]){
    await assert.rejects(setupWindow(()=>result).triAISetup.saved(),{message:'BAD_FRAME'})
  }
  for(const result of [null,{repositories:[receipt.repositories[0]]},
    {repositories:[...receipt.repositories].reverse()}]){
    await assert.rejects(setupWindow(()=>result).triAISetup.save(pins),{message:'BAD_FRAME'})
  }
  await assert.rejects(setupWindow(()=>Promise.reject('STALE')).triAISetup.save(pins),{message:'STALE'})
})

test('setup cancellation on unload rejects a late profile and overlapping requests',async()=>{
  let complete
  const window=setupWindow(()=>new Promise(resolve=>{complete=resolve}))
  const pending=window.triAISetup.saved()
  await assert.rejects(window.triAISetup.save(pins),{message:'BUSY'})
  window.dispatchEvent(new Event('pagehide'))
  complete(receipt)
  await assert.rejects(pending,{message:'FORBIDDEN'})
})

function load(invoke, href='tauri://localhost/index.html#/overview', metadata=grant, child=false) {
  const window = {location:{href}, __TAURI_INTERNALS__:{invoke}}
  window.top = child ? {} : window
  vm.runInNewContext('(' + source + ')(metadata)', {URL,window,metadata,TextEncoder,TextDecoder,atob,btoa})
  return window.triAI
}

test('only authorized top-level app documents receive the bridge', () => {
  for (const url of ['https://example.invalid/', 'tauri://localhost.invalid/', 'tauri://localhost/index.html?x=1',
                     'file:///tmp/index.html','tauri://localhost/assets/a.js', 'http://127.0.0.1:5173/']) {
    assert.equal(load(null,url),undefined)
  }
  assert.equal(load(null,undefined,grant,true),undefined)
  assert.equal(load(null,undefined,{...grant,workspace:''}),undefined)
  assert.equal(load(null,undefined,{...grant,packaged:false}),undefined)
  assert.ok(load(null,'http://127.0.0.1:5173/',{...grant,packaged:false}))
  assert.ok(load(null,'http://tauri.localhost/'))
  assert.ok(load(null,'tauri://localhost'))
  assert.ok(load(null,'tauri://localhost#/overview?tab=main'))
  assert.equal(load(null,'tauri://localhost?'),undefined)
  assert.equal(load(null,'tauri://localhost?x=1'),undefined)
  assert.equal(load(null,'tauri://localhost',grant,true),undefined)
})

test('fixed command names and no public raw invoke', async () => {
  const calls=[]
  const host=load((command,args)=>calls.push([command,args]))
  assert.ok(Object.isFrozen(host))
  assert.equal(host.invoke,undefined)
  await host.send(frame)
  await host.cancel('1')
  assert.deepEqual(JSON.parse(JSON.stringify(calls)),[['triai_read',{frame}],['triai_cancel',{id:'1'}]])
})

test('transient errors with private diagnostics are hidden and retryable', async () => {
  let n=0
  const host=load(()=>{if (!n++) throw Error('/private/file:contents'); return {id:'1'}})
  const events=[]
  host.subscribe(event=>events.push(event))
  await assert.rejects(host.send(frame),{message:'UNAVAILABLE'})
  assert.equal((await host.send(frame)).id,'1')
  assert.deepEqual(events,[])
})

test('revocation blocks late results, new calls and removed listeners',async ()=>{
  for (const reject of [()=>Promise.reject('UNAUTHORIZED'),()=>({id:'2',error:'FORBIDDEN'})]) {
    let complete
    const host=load((_,{frame})=>frame.id==='1'?new Promise(resolve=>{complete=resolve}):reject())
    const events=[]
    host.subscribe(()=>events.push('removed'))()
    host.subscribe(event=>events.push(event))
    const first=host.send(frame)
    await assert.rejects(host.send({...frame,id:'2'}),{message:'FORBIDDEN'})
    complete({id:'1',data:'old'})
    await assert.rejects(first,{message:'FORBIDDEN'})
    await assert.rejects(host.send(frame),{message:'FORBIDDEN'})
    assert.deepEqual(events,['revoked'])
  }
})

function management(invoke,meta={...grant,repository:'one'},child=false,url) {
  const href=url??(meta.packaged?'tauri://localhost/index.html':'http://127.0.0.1:5173/')
  const window=Object.assign(new EventTarget(),{location:{href},__TAURI_INTERNALS__:{invoke}})
  window.top=child?{}:window
  vm.runInNewContext('(' + source + ')(metadata)',{URL,window,TextEncoder,TextDecoder,atob,btoa,metadata:meta})
  return window
}
const status={id:'sync-1',op:'repository_sync',args:{workspace:'workspace',repository:'one',action:'status'}}

test('WebKit root receives its original grant and handles idle native revocation', async()=>{
  for(const href of ['tauri://localhost','tauri://localhost#/repositories']) {
    let calls=0
    const window=management((_,{frame})=>{calls++;return {id:frame.id}},undefined,false,href)
    const port=window.triAIRepositories
    assert.equal(port.workspace,window.triAI.workspace)
    assert.equal(port.generation,window.triAI.generation)
    const events=[]
    port.subscribe(event=>events.push(event))
    window.dispatchEvent(new Event('triai:repositories-retired'))
    window.dispatchEvent(new Event('triai:repositories-retired'))
    port.subscribe(event=>events.push('late:'+event))
    assert.deepEqual(events,['revoked','late:revoked'])
    await assert.rejects(port.send(status),{message:'FORBIDDEN'})
    assert.equal(calls,0)
    assert.equal((await window.triAI.send(frame)).id,'1')
  }
})

test('native shutdown drops a reply already queued for delivery',async()=>{
  let complete
  const window=management(()=>new Promise(resolve=>{complete=resolve}))
  const pending=window.triAIRepositories.send(status)
  window.dispatchEvent(new Event('triai:repositories-retired'))
  complete({id:status.id,result:{}})
  await assert.rejects(pending,{message:'FORBIDDEN'})
})

test('the separate repository bridge requires an explicit packaged top-level grant',async()=>{
  assert.equal(management(null,grant).triAIRepositories,undefined)
  assert.equal(management(null,{...grant,repository:'one',packaged:false}).triAIRepositories,undefined)
  assert.equal(management(null,undefined,true).triAIRepositories,undefined)
  const calls=[]
  const {triAI,triAIRepositories:port}=management((cmd,{frame})=>{
    calls.push(cmd)
    return {id:frame.id,result:{}}
  })
  assert.equal(port.generation,triAI.generation)
  assert.ok(Object.isFrozen(port)&&Object.isFrozen(port.repositories))
  assert.deepEqual([...port.repositories],['one'])
  assert.equal(triAI.repositories,undefined)
  for(const invalid of [{...status,id:'sync-0'},{...status,op:'query'},
                         {...status,args:{...status.args,repository:'two'}}]){
    await assert.rejects(port.send(invalid),{message:'BAD_FRAME'})
  }
  await port.send(status)
  await triAI.send(frame)
  assert.deepEqual(calls,['triai_repository_sync','triai_read'])
})

test('a lost management port is retired independently of ordinary reads',async()=>{
  const events=[]
  const {triAI,triAIRepositories:port}=management((cmd,{frame})=>{
    if(cmd==='triai_read') return {id:frame.id}
    if(frame.id==='sync-1') return {id:frame.id,error:'STALE_PARENT'}
    return {id:frame.id,error:'FORBIDDEN'}
  })
  port.subscribe(event=>events.push(event))
  assert.equal((await port.send(status)).error,'STALE_PARENT')
  await assert.rejects(port.send({...status,id:'sync-2'}),{message:'FORBIDDEN'})
  await assert.rejects(port.send(status),{message:'FORBIDDEN'})
  assert.deepEqual(events,['revoked'])
  assert.equal((await triAI.send(frame)).id,'1')
})

test('revoking the reader discards pending management replies',async()=>{
  let finish
  const {triAI,triAIRepositories:port}=management(cmd=>{
    if(cmd==='triai_read') return Promise.reject('UNAUTHORIZED')
    return new Promise(resolve=>{finish=resolve})
  })
  const events=[]
  port.subscribe(event=>events.push(event))
  const pending=port.send(status)
  await assert.rejects(triAI.send(frame),{message:'FORBIDDEN'})
  finish({id:'sync-1',result:{}})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  assert.deepEqual(events,['revoked'])
})

test('task commands are scoped to the authorized repository port',async()=>{
  const calls=[]
  const {triAI,triAIRepositories:port}=management((cmd,{frame})=>{
    calls.push([cmd,frame.op])
    return {id:frame.id,result:{}}
  })
  assert.equal(triAI.task,undefined)
  const task={id:'task-1',op:'jobs',args:{workspace:'workspace',repository:'one'}}
  for(const bad of [status,{...task,id:'task-0'},{...task,id:'sync-1'},
    {...task,op:'build'},{...task,op:'query'},{...task,op:'repository_jobs'},
    {...task,args:{...task.args,workspace:'other'}},{...task,args:{...task.args,repository:'two'}}]){
    await assert.rejects(port.task(bad),{message:'BAD_FRAME'})
  }
  await assert.rejects(port.send(task),{message:'BAD_FRAME'})
  const ops=['jobs','job_events','job_cancel','job_retry']
  for(const op of ops) await port.task({...task,op})
  assert.deepEqual(calls,ops.map(op=>['triai_repository_task',op]))
})

test('a task can be busy without retiring the port, stale replies after revocation are discarded',async()=>{
  let count=0,finish
  const {triAI,triAIRepositories:port}=management((cmd,{frame})=>{
    if(cmd==='triai_read')return {id:frame.id}
    if(cmd==='triai_repository_sync')return {id:frame.id,error:'FORBIDDEN'}
    if(!count++)return Promise.reject('BUSY')
    return new Promise(resolve=>{finish=resolve})
  })
  const task={id:'task-1',op:'jobs',args:{workspace:'workspace',repository:'one'}}
  assert.equal((await port.task(task)).error,'BUSY')
  const pending=port.task(task)
  await assert.rejects(port.send(status),{message:'FORBIDDEN'})
  finish({id:task.id,result:{job_ids:['old']}})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(port.task(task),{message:'FORBIDDEN'})
  assert.equal((await triAI.send(frame)).id,'1')
})

const sourceGrant = {...grant,repository:'one',sourceEnabled:true}
const callFrame = {id:'source-1',op:'call_source',args:{
  workspace:'workspace',repository:'one',release:'a',honey_id:'h',args:['0','1','18446744073709551616']
}}
test('call source requires an explicit independent grant on the packaged window', async()=>{
  for(const sourceEnabled of [undefined,false,1,'true']) {
    const window=management(null,{...sourceGrant,sourceEnabled})
    assert.equal('source' in window.triAIRepositories,false)
    assert.equal('source' in window.triAI,false)
  }
  assert.equal(management(null,{...grant,sourceEnabled:true}).triAIRepositories,undefined)
  assert.equal(management(null,sourceGrant,true).triAIRepositories,undefined)
  assert.equal(management(null,{...sourceGrant,packaged:false}).triAIRepositories,undefined)
  const calls=[]
  const {triAIRepositories:port}=management((command,{frame})=>{
    calls.push(command)
    return {id:frame.id,result:{...frame.args,chunk:'YQ==',offset:'0'}}
  },sourceGrant)
  for(const bad of [status,{...callFrame,id:'source-01'},{...callFrame,op:'source'},
    {...callFrame,args:{...callFrame.args,workspace:'other'}},
    {...callFrame,args:{...callFrame.args,repository:'other'}}]){
    await assert.rejects(port.source(bad),{message:'BAD_FRAME'})
  }
  await assert.rejects(port.send(callFrame),{message:'BAD_FRAME'})
  await assert.rejects(port.task(callFrame),{message:'BAD_FRAME'})
  assert.equal((await port.source(callFrame)).result.chunk,'YQ==')
  assert.deepEqual(calls,['triai_repository_source'])
})

test('the archive port discards mismatched replies and bytes received after revocation',async()=>{
  const wrong=management(()=>({id:'source-2',result:{chunk:'YQ=='}}),sourceGrant)
  await assert.rejects(wrong.triAIRepositories.source(callFrame),{message:'BAD_FRAME'})
  await assert.rejects(wrong.triAIRepositories.source(callFrame),{message:'FORBIDDEN'})
  let finish
  const window=management(()=>new Promise(resolve=>{finish=resolve}),sourceGrant)
  const pending=window.triAIRepositories.source(callFrame)
  window.dispatchEvent(new Event('triai:repositories-retired'))
  finish({id:callFrame.id,result:{...callFrame.args,chunk:'YQ==',offset:'0'}})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(window.triAIRepositories.source(callFrame),{message:'FORBIDDEN'})
})

const directoryGrant={...grant,repository:'one',directoryEnabled:true}
const directoryFrame={id:'directory-1',op:'list_directory',args:{
  workspace:'workspace',repository:'one',release:'a',path:'',cursor:null
}}

test('a scoped directory refusal preserves synchronization and source access',async()=>{
  const events=[]
  const {triAIRepositories:port}=management((cmd,{frame})=>
    cmd==='triai_repository_directory'?{id:frame.id,error:'FORBIDDEN'}:{id:frame.id,result:{}},
    {...directoryGrant,sourceEnabled:true})
  port.subscribe(event=>events.push(event))
  const denied=await port.directory(directoryFrame)
  assert.equal(denied.id,directoryFrame.id)
  assert.equal(denied.error,'FORBIDDEN')
  assert.equal((await port.source(callFrame)).id,callFrame.id)
  assert.equal((await port.send(status)).id,status.id)
  assert.deepEqual(events,[])
  const lost=management(()=>({id:directoryFrame.id,error:'UNAUTHORIZED'}),directoryGrant).triAIRepositories
  await assert.rejects(lost.directory(directoryFrame),{message:'FORBIDDEN'})
  await assert.rejects(lost.send(status),{message:'FORBIDDEN'})
})

test('only an independent packaged directory grant exposes listing',async()=>{
  for(const directoryEnabled of [undefined,false,1,'true']){
    const window=management(null,{...sourceGrant,directoryEnabled})
    assert.equal('directory' in window.triAIRepositories,false)
  }
  assert.equal(management(null,{...grant,directoryEnabled:true}).triAIRepositories,undefined)
  assert.equal(management(null,directoryGrant,true).triAIRepositories,undefined)
  assert.equal(management(null,{...directoryGrant,packaged:false}).triAIRepositories,undefined)
  const calls=[]
  const {triAI,triAIRepositories:port}=management((cmd,{frame})=>{
    calls.push(cmd)
    const {workspace,repository,release,path}=frame.args
    return {id:frame.id,result:{workspace,repository,release,path,commit:'a'.repeat(40),entries:[],next:null}}
  },directoryGrant)
  assert.equal('directory' in triAI,false)
  assert.equal('source' in port,false)
  await assert.rejects(port.send(directoryFrame),{message:'BAD_FRAME'})
  await assert.rejects(port.task(directoryFrame),{message:'BAD_FRAME'})
  for(const bad of [status,callFrame,{...directoryFrame,op:'read_file'},{...directoryFrame,path:'x'},
    ...['0','01','-1','1'.repeat(119)].map(n=>({...directoryFrame,id:'directory-'+n})),
    ...[{workspace:'other'},{repository:'other'},{release:' '},{cursor:'A'.repeat(64)},
      {cursor:undefined},{offset:1},...['/tmp','a/','a//b','a/.','..','a/../b','a:b','a\\b','a\n',
        '文'.repeat(86),Array(17).fill('a'.repeat(255)).join('/')].map(path=>({path}))]
      .map(patch=>({...directoryFrame,args:{...directoryFrame.args,...patch}}))]){
    await assert.rejects(port.directory(bad),{message:'BAD_FRAME'})
  }
  assert.equal((await port.directory(directoryFrame)).result.path,'')
  const path='源码/'+'文'.repeat(85)
  const page={id:'directory-'+'1'.repeat(118),op:'list_directory',
    args:{...directoryFrame.args,path,cursor:'0'.repeat(64)}}
  assert.equal((await port.directory(page)).result.path,path)
  assert.deepEqual(calls,['triai_repository_directory','triai_repository_directory'])
})

test('directory and archive channels cannot be substituted and stale pages are dropped',async()=>{
  let resolve
  const both={...directoryGrant,sourceEnabled:true}
  const window=management(()=>new Promise(done=>{resolve=done}),both)
  const port=window.triAIRepositories
  await assert.rejects(port.source(directoryFrame),{message:'BAD_FRAME'})
  await assert.rejects(port.directory(callFrame),{message:'BAD_FRAME'})
  const pending=port.directory(directoryFrame)
  window.dispatchEvent(new Event('triai:repositories-retired'))
  resolve({id:directoryFrame.id,result:{entries:[{name:'old',directory:false}]}})
  await assert.rejects(pending,{message:'FORBIDDEN'})
  await assert.rejects(port.directory(directoryFrame),{message:'FORBIDDEN'})
  const mismatched=management(()=>({id:'directory-2',result:{}}),directoryGrant).triAIRepositories
  await assert.rejects(mismatched.directory(directoryFrame),{message:'BAD_FRAME'})
  await assert.rejects(mismatched.directory(directoryFrame),{message:'FORBIDDEN'})
})

const positionGrant = {...grant,positionEnabled:true,repository:null}
const position = {workspace:grant.workspace,release:'a',file:'259',entity:'262',honey_id:'a'.repeat(64)}
const excerpt = {...position,offset:'16',chunk:'cmVzb2x2ZQ=='}

test('position source is an explicit reader-only capability with one private command',async()=>{
  for(const meta of [grant,sourceGrant,directoryGrant,{...grant,positionEnabled:1},
    {...grant,positionEnabled:'true'},{...grant,positionEnabled:false},
    {...positionGrant,packaged:false},{...positionGrant,repository:'one'}]){
    const reader=management(null,meta).triAI
    assert.equal(reader.positionSource,undefined)
    assert.equal(reader.subscribePositionReset,undefined)
  }
  assert.equal(management(null,positionGrant,true).triAI,undefined)
  const calls=[]
  const window=management((cmd,args)=>{
    calls.push(JSON.parse(JSON.stringify([cmd,args])))
    return excerpt
  },positionGrant)
  assert.equal(window.triAIRepositories,undefined)
  assert.equal(typeof window.triAI.subscribePositionReset,'function')
  assert.deepEqual(calls,[])
  const result=await window.triAI.positionSource(position)
  assert.deepEqual({...result},excerpt)
  assert.deepEqual(calls,[['triai_position_source',{subject:position}]])
})

test('position source rejects noncanonical identities and path or byte-range selection before IPC',async()=>{
  let calls=0
  const host=management(()=>{calls++;return excerpt},positionGrant).triAI
  for(const request of [null,{},[],{...position,workspace:'other'},{...position,release:''},
    {...position,path:'/private/source'},{...position,offset:'2'},{...position,file:259},
    {...position,release:'蜜'.repeat(1400)},{...position,release:'a\n'},
    {...position,file:'00'},{...position,entity:'-1'},{...position,entity:'1'.repeat(129)},
    {...position,honey_id:'a'.repeat(63)},{...position,honey_id:'A'.repeat(64)}]){
    await assert.rejects(host.positionSource(request),{message:'BAD_FRAME'})
  }
  await assert.rejects(host.positionSource(position,{}),{message:'BAD_FRAME'})
  assert.equal(calls,0)
})

test('an outstanding position source read pins its subject and excludes another read',async()=>{
  let complete,calls=0
  const host=management(()=>new Promise(resolve=>{calls++;complete=resolve}),positionGrant).triAI
  const request={...position}
  const pending=host.positionSource(request)
  request.entity='263'
  await assert.rejects(host.positionSource(request),{message:'BUSY'})
  complete({...excerpt,entity:'263'})
  await assert.rejects(pending,{message:'BAD_FRAME'})
  assert.equal(calls,1)
})

test('position source checks all five echoed identities, exact fields and a bounded UTF-8 excerpt',async()=>{
  const read=reply=>management(()=>reply,positionGrant).triAI.positionSource(position)
  for(const reply of [null,{},true,{...excerpt,workspace:'other'},{...excerpt,release:'b'},
    {...excerpt,file:'260'},{...excerpt,entity:'261'},{...excerpt,honey_id:'b'.repeat(64)},
    {...excerpt,path:'/private/source'},{...excerpt,offset:16},{...excerpt,offset:'01'},
    {...excerpt,offset:'18446744073709551615'},
    {...excerpt,offset:'9007199254740991'},
    {...excerpt,chunk:''},{...excerpt,chunk:'Zg'},{...excerpt,chunk:'Zh=='},
    {...excerpt,chunk:'/w=='},{...excerpt,chunk:btoa('x'.repeat(65537))}]){
    await assert.rejects(read(reply),{message:'BAD_FRAME'})
  }
  const boundary={...excerpt,chunk:btoa('x'.repeat(65536))}
  assert.deepEqual({...await read(boundary)},boundary)
})

test('scoped refusal retains ordinary reads and never reveals private native diagnostics',async()=>{
  for(const [error,message] of [['FORBIDDEN','FORBIDDEN'],['BAD_SOURCE','BAD_SOURCE'],
    ['BUSY','BUSY'],['/private/store','UNAVAILABLE'],[new Error('private'),'UNAVAILABLE']]){
    const host=management(cmd=>cmd==='triai_position_source'?Promise.reject(error):{id:'1'},positionGrant).triAI
    const events=[]
    host.subscribe(event=>events.push(event))
    await assert.rejects(host.positionSource(position),{message})
    assert.equal((await host.send(frame)).id,'1')
    assert.deepEqual(events,[])
  }
})

test('read and cancel transport loss invalidate outstanding excerpts across successful reader recovery',async()=>{
  for(const operation of ['send','cancel']){
    let finish,offline=true
    const host=management(cmd=>{
      if(cmd==='triai_position_source'){
        if(!finish)return new Promise(resolve=>{finish=resolve})
        return excerpt
      }
      if(offline)return Promise.reject('UNAVAILABLE')
      return {id:'1'}
    },positionGrant).triAI
    const events=[],order=[]
    host.subscribe(event=>events.push(event))
    host.subscribePositionReset((...args)=>order.push(['reset',...args]))
    const pending=host.positionSource(position)
    const failure=operation==='send'?host.send(frame):host.cancel(frame.id)
    await assert.rejects(failure.catch(error=>{
      order.push(['rejected',error.message])
      throw error
    }),{message:'UNAVAILABLE'})
    assert.deepEqual(order,[['reset'],['rejected','UNAVAILABLE']])
    offline=false
    assert.equal((await host.send(frame)).id,'1')
    finish(excerpt)
    await assert.rejects(pending,{message:'UNAVAILABLE'})
    assert.deepEqual({...await host.positionSource(position)},excerpt)
    assert.equal(order.length,2)
    assert.deepEqual(events,[])
  }
})

test('position transport loss resets active excerpt subscribers before rejection without retiring the reader',async()=>{
  let offline=true
  const host=management(cmd=>cmd!=='triai_position_source'?{id:'1'}:
    offline?Promise.reject('UNAVAILABLE'):excerpt,positionGrant).triAI
  const order=[],events=[]
  host.subscribe(event=>events.push(event))
  host.subscribePositionReset(()=>{throw new Error('observer failed')})
  const stop=host.subscribePositionReset(()=>order.push('first'))
  host.subscribePositionReset(()=>order.push('second'))
  const fail=()=>host.positionSource(position).catch(error=>{
    order.push('rejected')
    throw error
  })
  await assert.rejects(fail(),{message:'UNAVAILABLE'})
  assert.deepEqual(order,['first','second','rejected'])
  stop()
  await assert.rejects(fail(),{message:'UNAVAILABLE'})
  assert.deepEqual(order,['first','second','rejected','second','rejected'])
  offline=false
  assert.equal((await host.send(frame)).id,'1')
  assert.deepEqual({...await host.positionSource(position)},excerpt)
  assert.deepEqual(events,[])
})

test('late success or failure from an old connection cannot unlock or reset the new position read',async()=>{
  for(const staleSuccess of [true,false]){
    const replies=[]
    let resets=0
    const host=management(cmd=>{
      if(cmd==='triai_read')return Promise.reject('UNAVAILABLE')
      if(replies.length===2)return excerpt
      return new Promise((resolve,reject)=>replies.push({resolve,reject}))
    },positionGrant).triAI
    host.subscribePositionReset(()=>{resets++})
    const old=host.positionSource(position)
    await assert.rejects(host.send(frame),{message:'UNAVAILABLE'})
    const fresh=host.positionSource(position)
    assert.equal(replies.length,2)
    if(staleSuccess)replies[0].resolve(excerpt)
    else replies[0].reject('UNAVAILABLE')
    await assert.rejects(old,{message:'UNAVAILABLE'})
    await assert.rejects(host.positionSource(position),{message:'BUSY'})
    replies[1].resolve(excerpt)
    assert.deepEqual({...await fresh},excerpt)
    assert.equal(resets,1)
  }
})

test('scoped errors and contention cannot reset other displayed or outstanding excerpts',async()=>{
  const failures=['BAD_SOURCE','BUSY','FORBIDDEN']
  let finish,resets=0
  const host=management(cmd=>{
    if(cmd!=='triai_position_source')return {id:'1'}
    if(failures.length)return Promise.reject(failures.shift())
    return new Promise(resolve=>{finish=resolve})
  },positionGrant).triAI
  host.subscribePositionReset(()=>{resets++})
  for(const message of [...failures]){
    await assert.rejects(host.positionSource(position),{message})
  }
  const pending=host.positionSource(position)
  await assert.rejects(host.positionSource(position),{message:'BUSY'})
  finish(excerpt)
  assert.deepEqual({...await pending},excerpt)
  assert.equal((await host.send(frame)).id,'1')
  assert.equal(resets,0)
})

test('position source cannot deliver a late result across reader revocation or pagehide',async()=>{
  for(const unload of [true,false]){
    let finish, calls=0
    const window=management(cmd=>{
      if(cmd==='triai_read')return Promise.reject('UNAUTHORIZED')
      calls++
      return new Promise(done=>{finish=done})
    },positionGrant)
    const host=window.triAI
    const pending=host.positionSource(position)
    if(unload)window.dispatchEvent(new Event('pagehide'))
    else await assert.rejects(host.send(frame),{message:'FORBIDDEN'})
    finish(excerpt)
    await assert.rejects(pending,{message:'FORBIDDEN'})
    await assert.rejects(host.positionSource(position),{message:'FORBIDDEN'})
    assert.equal(calls,1)
  }
})

test('a lost parent grant during position source retires the whole reader',async()=>{
  const events=[]
  let calls=0
  const host=management(()=>{calls++;return Promise.reject('UNAUTHORIZED')},positionGrant).triAI
  host.subscribe(event=>events.push(event))
  await assert.rejects(host.positionSource(position),{message:'FORBIDDEN'})
  await assert.rejects(host.send(frame),{message:'FORBIDDEN'})
  assert.deepEqual(events,['revoked'])
  assert.equal(calls,1)
})

const callGrant={...grant,repository:null,positionEnabled:false,callEnabled:true}
const callSubject={workspace:grant.workspace,release:'a',target:'266',site:'265',
  callee:'264',honey_id:'b'.repeat(64)}
const callExcerpt={...callSubject,offset:'73',chunk:'bG9va3Vw'}

test('R18 and R04 source grants are exclusive and cannot be inferred from a repository or request',async()=>{
  for(const meta of [grant,sourceGrant,directoryGrant,{...grant,callEnabled:true},
    {...callGrant,packaged:false},{...callGrant,repository:'one'},
    {...callGrant,positionEnabled:true},{...callGrant,positionEnabled:0},
    {...callGrant,callEnabled:1},{...callGrant,callEnabled:'true'}]){
    const host=management(null,meta).triAI
    assert.equal(host.callSource,undefined)
    assert.equal(host.positionSource,undefined)
    assert.equal(host.subscribePositionReset,undefined)
  }
  assert.equal(management(null,callGrant,true).triAI,undefined)
  const positionOnly=management(null,positionGrant).triAI
  assert.equal(positionOnly.callSource,undefined)
  await assert.rejects(positionOnly.positionSource(callSubject),{message:'BAD_FRAME'})
  const calls=[]
  const window=management((cmd,args)=>{
    calls.push(JSON.parse(JSON.stringify([cmd,args])))
    return callExcerpt
  },callGrant)
  assert.equal(window.triAIRepositories,undefined)
  const host=window.triAI
  assert.equal(host.positionSource,undefined)
  assert.equal(typeof host.subscribePositionReset,'function')
  assert.equal(calls.length,0)
  assert.deepEqual({...await host.callSource(callSubject)},callExcerpt)
  assert.deepEqual(calls,[['triai_position_source',{subject:callSubject}]])
})

test('R18 rejects caller as target, mixed fields, malformed numbers and selectable paths before dispatch',async()=>{
  let invoked=0
  const host=management(()=>{invoked++;return callExcerpt},callGrant).triAI
  const {target,...withoutTarget}=callSubject
  for(const request of [null,position,{...withoutTarget,caller:'262'},
    {...callSubject,caller:'262'},{...callSubject,file:'259'},{...callSubject,entity:'262'},
    {...callSubject,workspace:'other'},{...callSubject,release:''},{...callSubject,release:'a\n'},
    {...callSubject,path:'src/main.ets'},{...callSubject,offset:'0'},{...callSubject,chunk:'Zg=='},
    {...callSubject,honey_id:'B'.repeat(64)}, {...callSubject,honey_id:'a'.repeat(63)},
    Object.defineProperty({...callSubject},'caller',{value:'262'}),
    {...callSubject,get target(){throw Error('private getter')}}]){
    await assert.rejects(host.callSource(request),{message:'BAD_FRAME'})
  }
  for(const key of ['target','site','callee']){
    for(const value of [undefined,Number(target),'-1','00','+1','1'.repeat(129)]){
      await assert.rejects(host.callSource({...callSubject,[key]:value}),{message:'BAD_FRAME'})
    }
  }
  await assert.rejects(host.callSource(callSubject,{}),{message:'BAD_FRAME'})
  assert.equal(invoked,0)
})

test('R18 binds every echoed identity and validates source bytes before delivery',async()=>{
  const read=reply=>management(()=>reply,callGrant).triAI.callSource(callSubject)
  for(const key of Object.keys(callSubject)){
    const other=key==='honey_id'?'c'.repeat(64):'262'
    await assert.rejects(read({...callExcerpt,[key]:other}),{message:'BAD_FRAME'})
  }
  for(const reply of [excerpt,{...callExcerpt,file:'259'}, {...callExcerpt,offset:'01'},
    {...callExcerpt,chunk:'Zh=='},{...callExcerpt,chunk:'/w=='},{...callExcerpt,chunk:''},
    {...callExcerpt,chunk:btoa('x'.repeat(65537))}]){
    await assert.rejects(read(reply),{message:'BAD_FRAME'})
  }
})

test('R18 retries require a fresh request after transport reset and cannot accept late bytes',async()=>{
  const pending=[],events=[]
  const host=management(cmd=>{
    if(cmd==='triai_read')return Promise.reject('UNAVAILABLE')
    return new Promise(done=>pending.push(done))
  },callGrant).triAI
  host.subscribePositionReset(()=>events.push('reset'))
  const blocked=host.callSource(callSubject)
  await assert.rejects(host.callSource(callSubject),{message:'BUSY'})
  await assert.rejects(host.send(frame),{message:'UNAVAILABLE'})
  assert.deepEqual(events,['reset'])
  assert.equal(pending.length,1)
  const fresh=host.callSource(callSubject)
  pending[0](callExcerpt)
  await assert.rejects(blocked,{message:'UNAVAILABLE'})
  await assert.rejects(host.callSource(callSubject),{message:'BUSY'})
  pending[1](callExcerpt)
  assert.deepEqual({...await fresh},callExcerpt)
})

test('R18 scoped refusal preserves ordinary reads; parent revocation and pagehide block late replies',async()=>{
  for(const losePage of [true,false]){
    let complete,denied=false
    const window=management(cmd=>{
      if(cmd==='triai_read')return denied?Promise.reject('UNAUTHORIZED'):{id:'1'}
      if(!denied)return Promise.reject('FORBIDDEN')
      return new Promise(resolve=>{complete=resolve})
    },callGrant)
    const host=window.triAI
    await assert.rejects(host.callSource(callSubject),{message:'FORBIDDEN'})
    assert.equal((await host.send(frame)).id,'1')
    const events=[]
    host.subscribe(value=>events.push(value))
    denied=true
    const pending=host.callSource(callSubject)
    if(losePage)window.dispatchEvent(new Event('pagehide'))
    else await assert.rejects(host.send(frame),{message:'FORBIDDEN'})
    complete(callExcerpt)
    await assert.rejects(pending,{message:'FORBIDDEN'})
    await assert.rejects(host.callSource(callSubject),{message:'FORBIDDEN'})
    assert.deepEqual(events,['revoked'])
  }
})

test('restoring an existing profile permits only its next open without a new click',async()=>{
  const window=setupWindow(cmd=>cmd==='triai_setup_saved'?receipt:true,undefined,false,{},false,true)
  window.navigator.userActivation.isActive=false
  const api=window.triAISetup
  await api.saved()
  assert.equal(await api.open(),true)
  await assert.rejects(api.open(),{message:'FORBIDDEN'})
})

test('only a managed startup can resume one pending build after reading the selection',async()=>{
  for(const managed of [true,false]){
    const calls=[]
    const window=setupWindow(cmd=>{
      calls.push(cmd)
      return cmd==='triai_setup_saved'?receipt:{files:2,spans:1}
    },undefined,false,{},true,false,managed)
    window.navigator.userActivation.isActive=false
    const api=window.triAISetup
    await api.saved()
    if(managed)assert.deepEqual({...await api.build()},{files:2,spans:1})
    await assert.rejects(api.build(),{message:'FORBIDDEN'})
    assert.deepEqual(calls,managed?['triai_setup_saved','triai_setup_build']:['triai_setup_saved'])
  }
})
