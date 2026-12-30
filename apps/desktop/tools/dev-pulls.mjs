// Node-only development adapter. Keep credential slots outside serializable client state.
import {createServer} from 'node:http'
import {createHash, randomBytes} from 'node:crypto'

const slots = new WeakMap()
const github = 'https://api.github.com'
const gitcode = 'https://api.gitcode.com/api/v5'
const callbacks = new Map()
const callback = process.env.TRIAI_ORIGIN ? process.env.TRIAI_ORIGIN+'/__triai/oauth/callback' : 'http://127.0.0.1:51879/callback'
export const clients = {
  github: process.env.TRIAI_GITHUB_CLIENT_ID ?? 'Ov23lii9r18KKsWgM6At',
  gitcode: process.env.TRIAI_GITCODE_CLIENT_ID ?? 'c85a958a90dd452fa36ffc1973cc4f52',
}
function fail(code = 'BAD_FRAME') { throw new Error(code) }
const valid = token => typeof token === 'string' && /^[a-zA-Z0-9._~+/=-]{1,2048}$/.test(token)
const sha = value => typeof value === 'string' && /^(?:[a-fA-F0-9]{40}|[a-fA-F0-9]{64})$/.test(value)

// Only supply verified credentials to Git's HTTPS subprocess. Keep the same
// precedence as PR reads. Never widen OAuth scopes during a repository import.
export function gitCredentialEnvironment(session, origin) {
  if (!origin.startsWith('https://')) return {}
  const target = new URL(origin)
  if (target.username || target.password || target.search || target.hash || target.port) return {}
  const provider = target.origin === 'https://github.com' ? 'github'
    : target.origin === 'https://gitcode.com' ? 'gitcode' : null
  if (!provider || !/^\/(?:[\w.-]+\/)+[\w.-]+$/.test(target.pathname)) return {}
  if(session.web&&!session.canHost?.())return {}
  const slot = session.hosting?.read(provider)??slots.get(session)?.[provider]
  const token = slot?.manual ?? slot?.oauth
  const login = slot?.manual ? slot.manualLogin : slot?.oauthLogin
  if (!valid(token) || !login || /[:\p{Cc}]/u.test(login)) return {}
  // Node's child_process diagnostics can print environment values.
  if (process.env.NODE_DEBUG) fail('FETCH_FAILED')
  return {
    GIT_CONFIG_COUNT:'1',
    GIT_CONFIG_KEY_0:'http.' + target.origin + '/.extraHeader',
    GIT_CONFIG_VALUE_0:'Authorization: Basic ' + Buffer.from(login + ':' + token).toString('base64'),
  }
}

async function request(url, token, fields) {
  const headers = {Accept:'application/json', 'User-Agent':'triAI-desktop'}
  if (!fields) {
    if (!valid(token)) fail('AUTH')
    headers.Authorization = 'Bearer ' + token
  }
  const limit = fields ? 65536 : 33554432
  const send = () => fetch(url, {
    method:fields ? 'POST' : 'GET', headers, redirect:'error',
    body:fields ? new URLSearchParams(fields) : undefined,
    signal:AbortSignal.timeout(fields ? 25000 : 30000),
  })
  // Retry only connection setup failures, never replay an ambiguous token exchange.
  const response = await send().catch(async error => {
    if (url.startsWith('https://github.com/login/') &&
        ['UND_ERR_CONNECT_TIMEOUT','ETIMEDOUT','EAI_AGAIN'].includes(error.cause?.code))
      return send().catch(() => fail('IO'))
    fail('IO')
  })
  if (response.status !== 200) {
    await response.body?.cancel().catch(() => {})
    fail(({401:'AUTH',403:'DENIED',404:'ABSENT',429:'RATE'})[response.status] || 'IO')
  }
  const parts = []
  let size = 0
  try {
    for await (const bytes of response.body) {
      size += bytes.length
      if (size > limit) fail('IO')
      parts.push(bytes)
    }
  } catch { fail('IO') }
  try {
    const data = JSON.parse(Buffer.concat(parts, size).toString('utf8'))
    if (data && typeof data === 'object') return data
  } catch { /* No upstream body in errors. */ }
  fail('FORMAT')
}

function stop(slot, flow = slot.flow) {
  if (!flow) return
  if (slot.flow === flow) delete slot.flow
  callbacks.delete(flow.state)
  clearTimeout(flow.timer)
  flow.server?.close()
  flow.server?.closeAllConnections()
}

export function retainProvider(session,vault){
  const slot=slots.get(session)?.[session.provider]
  if(slot?.oauth&&slot.oauthLogin)vault.save(session.provider,'oauth',slot.oauth,slot.oauthLogin)
}

export function disposePulls(session) {
  const accounts = slots.get(session)
  slots.delete(session)
  for (const slot of Object.values(accounts ?? {})) {
    stop(slot)
    delete slot.manual
    delete slot.oauth
    delete slot.oauthLogin
    delete slot.manualLogin
    delete slot.saving
  }
}

async function listen(flow) {
  const server = flow.server = createServer({
    maxHeaderSize:8192, headersTimeout:3000, requestTimeout:4000,
  }, (req, res) => {
    const reply = (status, body) => {
      res.writeHead(status, {
        'Content-Type':'text/plain; charset=utf-8', 'Cache-Control':'no-store',
        'Referrer-Policy':'no-referrer', Connection:'close',
      })
      res.end(body)
    }
    if (req.method !== 'GET' || !req.url.startsWith('/callback?') || req.url.includes('#') ||
        req.headersDistinct.host?.length !== 1 || req.headers.host !== '127.0.0.1:51879' ||
        flow.received || Date.now() >= flow.end) return reply(400, '无效请求')
    const query = new URLSearchParams(req.url.slice('/callback?'.length))
    if (query.getAll('state').length !== 1 || query.get('state') !== flow.state) {
      return reply(400, '无效请求')
    }
    flow.received = true
    server.close()
    if (query.has('error')) flow.error = 'DENIED'
    else if (!query.get('code') || query.getAll('code').length !== 1) flow.error = 'AUTH'
    else flow.code = query.get('code')
    if (flow.error) return reply(400, '未授权，请返回 TriAI。')
    reply(200, '请返回 TriAI 查看登录结果。')
  })
  server.maxConnections = 8
  server.setTimeout(4000, socket => socket.destroy())
  await new Promise((resolve, reject) => {
    server.on('error', () => { flow.error = 'PORT'; reject(new Error('PORT')) })
    server.listen(51879, '127.0.0.1', resolve)
  })
  server.unref()
}

async function login(slot, gh, client, signIn) {
  if (typeof client !== 'string' || !/^[a-zA-Z0-9._-]{1,256}$/.test(client)) fail('CLIENT')
  stop(slot)
  const flow = slot.flow = {client, signIn, interval:1, end:Date.now() + 180000}
  try {
    let result
    if (gh) {
      const data = await request('https://github.com/login/device/code', null, {client_id:client})
      if (typeof data.user_code !== 'string' || typeof data.device_code !== 'string') fail('CLIENT')
      const interval = Number.isInteger(data.interval) ? Math.max(5, Math.min(900, data.interval)) : 5
      const expires = Number.isInteger(data.expires_in) ? Math.min(900, data.expires_in) : 900
      Object.assign(flow, {interval, device:data.device_code, next:Date.now()+interval*1000})
      result = {url:'https://github.com/login/device', code:data.user_code, interval, expires}
    } else {
      flow.state = randomBytes(32).toString('base64url')
      flow.verifier = randomBytes(32).toString('base64url')
      const query = new URLSearchParams({
        client_id:client, redirect_uri:callback, response_type:'code', state:flow.state,
        code_challenge:createHash('sha256').update(flow.verifier).digest('base64url'),
        code_challenge_method:'S256',
      })
      if(process.env.TRIAI_ORIGIN) callbacks.set(flow.state, flow)
      else await listen(flow)
      result = {url:'https://gitcode.com/oauth/authorize?' + query, interval:1, expires:180}
    }
    if (flow !== slot.flow) fail('EXPIRED')
    flow.end = Date.now() + result.expires*1000
    flow.timer = setTimeout(() => stop(slot, flow), result.expires*1000)
    flow.timer.unref()
    return result
  } catch (error) {
    stop(slot, flow)
    throw error
  }
}

async function verify(host, token) {
  const {login,id} = await request(host + '/user', token)
  if (typeof login !== 'string' || !login) fail('AUTH')
  return {login,subject:(Number.isSafeInteger(id)||typeof id==='string')?String(id):undefined}
}

async function poll(slot, host) {
  const flow = slot.flow
  if (!flow || Date.now() >= flow.end) { stop(slot); fail('EXPIRED') }
  const pending = () => ({pending:true, interval:flow.interval})
  const gh = host === github
  if (flow.busy || (gh ? Date.now() < flow.next : !flow.received && !flow.error)) return pending()
  flow.busy = true
  try {
    if (flow.error) fail(flow.error)
    const data = gh
      ? await request('https://github.com/login/oauth/access_token', null, {
        client_id:flow.client, device_code:flow.device, grant_type:'urn:ietf:params:oauth:grant-type:device_code',
      })
      : await request('https://gitcode.com/oauth/token', null, {
        grant_type:'authorization_code', client_id:flow.client, code:flow.code, code_verifier:flow.verifier,...(process.env.TRIAI_ORIGIN?{redirect_uri:callback}:{}),
      })
    if (flow !== slot.flow) fail('EXPIRED')
    if (gh && ['authorization_pending','slow_down'].includes(data.error)) {
      if (data.error === 'slow_down') flow.interval += 5
      flow.next = Date.now() + flow.interval*1000
      return pending()
    }
    if (data.error) fail(data.error === 'expired_token' ? 'EXPIRED' : 'DENIED')
    const result = await verify(host, data.access_token)
    if (flow !== slot.flow || Date.now() >= flow.end) fail('EXPIRED')
    slot.oauthLogin = result.login
    slot.oauth = data.access_token
    stop(slot, flow)
    return result
  } catch (error) {
    stop(slot, flow)
    throw error
  } finally { flow.busy = false }
}

function endpoint(host, op, {repo, number, page=1, base, head, path, ref}) {
  if (!Number.isSafeInteger(page) || page < 1 || page > 10000) fail()
  if (op === 'list') return host === github
    ? host + '/search/issues?q=is%3Apr+is%3Aopen+author%3A%40me&sort=updated&order=desc&per_page=30&page=' + page
    : host + '/user/pulls?state=open&scope=created_by_me&sort=updated&direction=desc&per_page=30&page=' + page
  if (typeof repo !== 'string' || repo.split('/').length !== 2 ||
      repo.split('/').some(name => !/^[a-zA-Z0-9._-]{1,200}$/.test(name) || name === '.' || name === '..')) fail()
  const root = host + '/repos/' + repo
  if (op === 'contents') {
    if (!sha(ref) || typeof path !== 'string' || path.length > 8192 ||
        path.split('/').some(s => !s || s === '.' || s === '..' || /[\x00-\x1f\x7f-\x9f]/.test(s))) fail()
    try { return root + '/contents/' + path.split('/').map(encodeURIComponent).join('/') + '?ref=' + ref }
    catch { fail() }
  }
  if (!Number.isSafeInteger(number) || number < 1) fail()
  if (op === 'view') return root + '/pulls/' + number
  if (op === 'files') return root + '/pulls/' + number + '/files?per_page=100&page=' + page
  if (op === 'compare' && sha(base) && sha(head)) return root + '/compare/' + base + '...' + head + '?per_page=1'
  fail()
}

export async function pulls(session, {provider, op, params = {}}, defaults=clients) {
  if (!['github','gitcode'].includes(provider) || !params || typeof params !== 'object' || Array.isArray(params)) fail()
  if (!slots.has(session)) slots.set(session, {github:{}, gitcode:{}})
  const slot = slots.get(session)[provider]
  if(session.hosting){
    if(!session.canHost?.())fail('PERMISSION')
    const saved=session.hosting.read(provider)
    for(const key of ['manual','manualLogin','oauth','oauthLogin'])slot[key]=saved[key]
  }
  const host = provider === 'github' ? github : gitcode
  const client = defaults[provider]
  switch (op) {
    case 'status':
      return {login:slot.manual?slot.manualLogin:slot.oauthLogin,manual:!!slot.manual, oauth:!!slot.oauth, connected:!!(slot.manual || slot.oauth), client}
    case 'login': return login(slot, host === github, session.web?client:(params.client ?? client),session.signIn===true)
    case 'poll': {
      const result=await poll(slot,host)
      if(session.hosting&&!session.canHost?.())fail('PERMISSION')
      if(!result.pending)session.hosting?.save(provider,'oauth',slot.oauth,slot.oauthLogin)
      return result
    }
    case 'logout':
      session.hosting?.save(provider,'oauth',null)
      stop(slot)
      delete slot.oauth
      delete slot.oauthLogin
      return null
    case 'erase':
      session.hosting?.save(provider,'manual',null)
      delete slot.saving
      delete slot.manual
      delete slot.manualLogin
      return null
    case 'save': {
      const saving = slot.saving = Symbol()
      const result = await verify(host, params.token)
      if(session.hosting&&!session.canHost?.())fail('PERMISSION')
      if (slot.saving !== saving) fail('CANCELLED')
      slot.manualLogin = result.login
      session.hosting?.save(provider,'manual',params.token,result.login)
      slot.manual = params.token
      return result
    }
    default: {
      const data = await request(endpoint(host, op, params), slot.manual ?? slot.oauth)
      if (op !== 'contents') return data
      if (data.type !== 'file' || data.encoding !== 'base64' || data.path !== params.path ||
          typeof data.content !== 'string') fail('FORMAT')
      return {content:data.content}
    }
  }
}

export function receiveCallback(req,res){
 const params=new URL(req.url,process.env.TRIAI_ORIGIN).searchParams
 const flow=callbacks.get(params.get('state'))
 res.setHeader('Content-Type','text/plain; charset=utf-8')
 res.setHeader('Referrer-Policy','no-referrer')
 if(!flow||params.getAll('state').length!==1||Date.now()>=flow.end){
  res.statusCode=400
  return res.end('授权请求已过期')
 }
 callbacks.delete(flow.state)
 flow.received=true
 if(params.has('error'))flow.error='DENIED'
 else if(params.getAll('code').length!==1||!params.get('code'))flow.error='AUTH'
 else flow.code=params.get('code')
 res.writeHead(303,{Location:flow.signIn?'/?oauth=signin':'/?oauth=hosting','Cache-Control':'no-store'})
 res.end()
}
