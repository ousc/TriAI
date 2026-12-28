({ packaged, protocol, workspace, generation, repository, sourceEnabled, directoryEnabled, bindingsEnabled, publications, positionEnabled, callEnabled, archiveEnabled, desktopStore, portableManagement, revokeEnabled, mcpCheck }) => {
  if (window.top !== window || !workspace?.trim() || !generation?.trim()) return
  const url = new URL(window.location.href)
  const allowed = packaged
    ? ['tauri://localhost', 'http://tauri.localhost', 'https://tauri.localhost']
    : ['http://127.0.0.1:5173']
  const root = url.protocol === 'tauri:' && url.pathname === ''
  if (!allowed.includes(url.protocol + '//' + url.host) || url.username || url.password ||
      url.href.split('#')[0].includes('?') || !(root || ['/', '/index.html'].includes(url.pathname))) return

  const listeners = new Set()
  const positionListeners = new Set()
  let positionEpoch = 0
  let revoked = false
  function subscribePositionReset(listener) {
    if (!revoked && typeof listener === 'function') positionListeners.add(listener)
    return () => { positionListeners.delete(listener) }
  }
  function resetPositions() {
    if (!hasExcerpt || revoked) return
    positionEpoch++
    for (const listener of [...positionListeners]) {
      if (!positionListeners.has(listener)) continue
      try { listener() } catch { /* one consumer cannot block another */ }
    }
  }
  function revoke() {
    if (revoked) return
    revoked = true
    positionListeners.clear()
    for (const listener of [...listeners]) {
      try { listener('revoked') } catch { /* do not disclose subscriber errors */ }
    }
    listeners.clear()
  }
  const denied = code => code === 'UNAUTHORIZED' || code === 'FORBIDDEN'
  let revoking = false
  function checkActive() {
    if (revoked) throw new Error('FORBIDDEN')
    if (revoking) throw new Error('BUSY')
  }
  async function revokeWindow(...args) {
    checkActive()
    if (args.length) throw new Error('BAD_FRAME')
    revoking = true
    try {
      let reply
      try {
        reply = await window.__TAURI_INTERNALS__.invoke('triai_revoke', {grant:{workspace,generation}})
      } catch (code) {
        throw new Error(denied(code) ? 'FORBIDDEN' : 'UNAVAILABLE')
      }
      const receipt = exactFields(reply, ['workspace','generation','disconnected'])
      if (!receipt || receipt.workspace !== workspace || receipt.generation !== generation ||
          receipt.disconnected !== true) throw new Error('BAD_FRAME')
      revoke()
    } finally {
      revoking = false
    }
  }
  async function dispatch(invoke) {
    checkActive()
    let response
    try {
      response = await invoke()
    } catch (code) {
      checkActive()
      if (denied(code)) revoke()
      if (code === 'UNAVAILABLE') resetPositions()
      throw new Error(revoked ? 'FORBIDDEN' : 'UNAVAILABLE')
    }
    checkActive()
    if (denied(response?.error)) revoke()
    if (revoked) throw new Error('FORBIDDEN')
    return response
  }
  // Only the native launch grant selects a subject schema. Never infer the
  // relation from request fields or fall back to the repository manager.
  const reader = packaged === true && repository == null
  // A private sync port can coexist with the installed reader. It grants
  // neither a desktop store nor an MCP check, which are pinned separately.
  const installedReader = desktopStore === true && (reader || (
    packaged === true && portableManagement === true && typeof repository === 'string' && repository.trim() &&
    sourceEnabled === false && directoryEnabled === false && publications === false && bindingsEnabled === false &&
    positionEnabled === false && callEnabled === false && archiveEnabled === false
  ))
  const ordinary = archiveEnabled === undefined || archiveEnabled === false
  const positions = reader && ordinary && positionEnabled === true && (callEnabled === undefined || callEnabled === false)
  const calls = reader && ordinary && callEnabled === true && positionEnabled === false
  const archives = reader && archiveEnabled === true && positionEnabled === false && callEnabled === false
  const hasExcerpt = positions || calls || archives
  const identifiers = archives ? ['relation','args','context_pages'] : calls ? ['target','site','callee'] : ['file','entity']
  const fields = ['workspace','release',...identifiers,'honey_id']
  // Read only own JSON fields and pin their values once across the IPC await.
  function exactFields(value, keys) {
    try {
      if (!value || typeof value !== 'object' || Array.isArray(value) ||
          Reflect.ownKeys(value).length !== keys.length) return
      const copy = {}
      for (const key of keys) {
        const field = Object.getOwnPropertyDescriptor(value,key)
        if (!field?.enumerable || !Object.hasOwn(field,'value')) return
        copy[key] = field.value
      }
      return Object.freeze(copy)
    } catch { return undefined }
  }
  const decimal = value => typeof value === 'string' && /^(?:0|[1-9][0-9]{0,127})$/.test(value)
  let pendingEpoch
  if (hasExcerpt || mcpCheck === true) window.addEventListener?.('pagehide', revoke, {once:true})
  async function readExcerpt(...args) {
    checkActive()
    if (pendingEpoch === positionEpoch) throw new Error('BUSY')
    let subject = args.length === 1 && exactFields(args[0],fields)
    if (!subject) throw new Error('BAD_FRAME')
    if (archives) {
      if (typeof subject.relation !== 'string' || !/^R(04|36|38|56|57|60|61|62|64|80|81|82)$/.test(subject.relation)
          || !Number.isInteger(subject.context_pages) || subject.context_pages < 0 || subject.context_pages > 64
          || !Array.isArray(subject.args) || subject.args.length < 2 || subject.args.length > 7) throw new Error('BAD_FRAME')
      const ids = Array.from(subject.args)
      if (!ids.every(decimal)) throw new Error('BAD_FRAME')
      subject = Object.freeze({...subject,args:Object.freeze(ids)})
    }
    const {release,honey_id} = subject
    if (subject.workspace !== workspace || typeof release !== 'string' || !release.trim() ||
        /[\p{Cc}\p{Cs}]/u.test(release) || (!archives && !identifiers.every(key => decimal(subject[key]))) ||
        typeof honey_id !== 'string' || !/^[a-f0-9]{64}$/.test(honey_id) ||
        new TextEncoder().encode(JSON.stringify(subject)).length >= 4096) throw new Error('BAD_FRAME')
    const epoch = positionEpoch
    pendingEpoch = epoch
    let reply
    try {
      reply = await window.__TAURI_INTERNALS__.invoke('triai_position_source', {subject})
    } catch (code) {
      checkActive()
      if (code === 'UNAUTHORIZED') revoke()
      if (revoked) throw new Error('FORBIDDEN')
      if (epoch !== positionEpoch) throw new Error('UNAVAILABLE')
      if (code === 'FORBIDDEN') throw new Error('FORBIDDEN')
      if (code === 'UNAVAILABLE') resetPositions()
      throw new Error(['BAD_SOURCE','BAD_FRAME','BUSY'].includes(code) ? code : 'UNAVAILABLE')
    } finally {
      if (pendingEpoch === epoch) pendingEpoch = undefined
    }
    checkActive()
    if (epoch !== positionEpoch) throw new Error('UNAVAILABLE')
    const details = archives ? ['kind','object','revision','location','start','end','size','more'] : []
    const received = exactFields(reply,[...fields,'offset','chunk',...details])
    if (!received || fields.some(key => key==='args'
      ? !Array.isArray(received.args) || received.args.length!==subject.args.length ||
          subject.args.some((id,i)=>id!==received.args[i])
      : received[key] !== subject[key])) {
      throw new Error('BAD_FRAME')
    }
    const {offset,chunk} = received
    if (!decimal(offset) || offset.length > 20 || typeof chunk !== 'string' ||
        !chunk.length || chunk.length > 87384) throw new Error('BAD_FRAME')
    try {
      const raw = atob(chunk)
      if (btoa(raw) !== chunk || !raw.length || raw.length > 65536 ||
          BigInt(offset) + BigInt(raw.length) > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error()
      new TextDecoder('utf-8',{fatal:true}).decode(Uint8Array.from(raw, c => c.charCodeAt(0)))
    } catch {
      throw new Error('BAD_FRAME')
    }
    if (archives) {
      const kind = subject.relation==='R04' ? 'code' : ['R81','R82'].includes(subject.relation) ? 'runtime' : 'document'
      if (received.kind!==kind || typeof received.more!=='boolean' ||
          !['size','revision','start','end'].every(key=>decimal(received[key])) ||
          !['object','location'].every(key=>typeof received[key]==='string' && received[key].trim() &&
            !/[\p{Cc}\p{Cs}]/u.test(received[key]))) throw new Error('BAD_FRAME')
      return {...received,...subject}
    }
    return {...subject,offset,chunk}
  }
  async function checkMcp(release) {
    checkActive()
    if (arguments.length !== 1 || typeof release !== 'string' || !release.trim() ||
        /[\p{Cc}\p{Cs}]/u.test(release) || new TextEncoder().encode(release).length > 1024) throw new Error('BAD_FRAME')
    if (window.navigator?.userActivation?.isActive === false) throw new Error('FORBIDDEN')
    let result
    try {
      result = await window.__TAURI_INTERNALS__.invoke('triai_mcp_check', {grant:{workspace,generation,release}})
    } catch (code) {
      checkActive()
      // A separate MCP peer can be denied without revoking the reader.
      if (denied(code)) throw new Error('FORBIDDEN')
      throw new Error(['BAD_FRAME','INSTALLATION','NO_RELEASE','BUSY','TIMEOUT'].includes(code) ? code : 'UNAVAILABLE')
    }
    checkActive()
    const receipt = exactFields(result, ['workspace','generation','release','bundled'])
    if (!receipt || receipt.workspace !== workspace || receipt.generation !== generation ||
        receipt.release !== release || typeof receipt.bundled !== 'boolean') throw new Error('BAD_FRAME')
    return receipt.bundled
  }
  Object.defineProperty(window, 'triAI', { value: Object.freeze({
    protocol, workspace, generation,
    ...(packaged === true && revokeEnabled === true ? {revoke:revokeWindow} : {}),
    ...(installedReader ? {desktopStore:true} : {}),
    ...(installedReader && mcpCheck === true ? {checkMcp} : {}),
    ...(positions ? {positionSource:readExcerpt,subscribePositionReset} : {}),
    ...(calls ? {callSource:readExcerpt,subscribePositionReset} : {}),
    ...(archives ? {archiveSource:readExcerpt,subscribePositionReset} : {}),
    send: frame => dispatch(() => window.__TAURI_INTERNALS__.invoke('triai_read', {frame})),
    cancel: id => dispatch(() => window.__TAURI_INTERNALS__.invoke('triai_cancel', {id})),
    subscribe(listener) {
      if (revoked) listener('revoked')
      else listeners.add(listener)
      return () => listeners.delete(listener)
    }
  }) })

  // Management is an independent, non-renewable capability. Losing the
  // reader also retires it, but losing the port leaves the reader usable.
  if (!packaged || typeof repository !== 'string' || !repository.trim()) return
  const observers = new Set()
  let closed = false
  function retire() {
    if (closed) return
    closed = true
    for (const fn of [...observers]) {
      try { fn('revoked') } catch { /* no diagnostic payloads */ }
    }
    observers.clear()
  }
  listeners.add(retire)
  window.addEventListener?.('triai:repositories-retired', retire, {once:true})
  if (publications === true || bindingsEnabled === true) window.addEventListener?.('pagehide', retire, {once:true})
  // Paths name archived entries only. The native boundary rechecks the
  // complete request and returned page, even for direct invoke calls.
  function directoryFrame(frame) {
    const {release,path,cursor}=frame.args
    if (frame.op!=='list_directory' || !/^directory-[1-9][0-9]{0,117}$/.test(frame.id) ||
        Object.keys(frame).length!==3 || Object.keys(frame.args).length!==5 ||
        typeof release!=='string' || !release.trim() || /[\p{Cc}\p{Cs}]/u.test(release) ||
        (cursor!==null && (typeof cursor!=='string' || !/^[a-f0-9]{64}$/.test(cursor))) ||
        typeof path!=='string' || path.length>4096 || /[\\:\p{Cc}\p{Cs}]/u.test(path)) return false
    if (!path) return true
    const encoder=new TextEncoder()
    return encoder.encode(path).length<=4096 && path.split('/').every(name=>
      name && name!=='.' && name!=='..' && encoder.encode(name).length<=255)
  }
  // Publications are pinned to the workspace. Only search can narrow its
  // results by repository. The grant still fixes the actual repository.
  const releaseId = value => typeof value==='string' && !!value.trim() && !/[\p{Cc}\p{Cs}]/u.test(value)
  const hexId = value => typeof value==='string' && /^[a-f0-9]{64}$/.test(value)
  function publicationFrame(input) {
    const frame=exactFields(input,['id','op','args'])
    if (!frame || typeof frame.id!=='string' || !/^publication-[1-9][0-9]{0,115}$/.test(frame.id)) return
    let args
    if (frame.op==='publication_search') {
      if (!frame.args || typeof frame.args!=='object') return
      const keys=['workspace','release','text','mode']
      for (const optional of ['repository','origin','cursor']) if (Object.hasOwn(frame.args,optional)) keys.push(optional)
      args=exactFields(frame.args,keys)
      if (!args || !releaseId(args.release) || !releaseId(args.text) ||
          new TextEncoder().encode(args.text).length>512 || !['exact','hybrid'].includes(args.mode) ||
          (Object.hasOwn(args,'repository') && !releaseId(args.repository)) ||
          (Object.hasOwn(args,'origin') && !['code','document','runtime'].includes(args.origin)) ||
          (Object.hasOwn(args,'cursor') && !hexId(args.cursor))) return
    } else if (frame.op==='overview' || frame.op==='symbol') {
      const keys=frame.op==='symbol'?['workspace','release','symbol']:['workspace','release']
      args=exactFields(frame.args,keys)
      if (!args || !releaseId(args.release)) return
      if (frame.op==='symbol' && !decimal(args.symbol)) return
    } else if (frame.op==='review_decide') {
      args=exactFields(frame.args,['workspace','release','revision','decision'])
      if (!args || !releaseId(args.release) || !releaseId(args.revision) ||
          typeof args.decision!=='string' || !/^[a-f0-9]{64}:(?:confirm|reject|withdraw)$/.test(args.decision)) return
    } else if (frame.op==='history' || frame.op==='compare' || frame.op==='review_queue') {
      const keys=frame.op==='compare'?['workspace','release','other_release']:
        frame.op==='review_queue'?['workspace','release']:['workspace']
      args=exactFields(frame.args,keys)
      if (!args) {
        args=exactFields(frame.args,[...keys,'cursor'])
        if (!args || !hexId(args.cursor)) return
      }
      if (frame.op!=='history' && !releaseId(args.release)) return
      if (frame.op==='compare' && !releaseId(args.other_release)) return
    } else return
    if (args.workspace!==workspace) return
    return Object.freeze({id:frame.id,op:frame.op,args})
  }
  function publicationReply(frame,input) {
    const reply=exactFields(input,['id','result']) ?? exactFields(input,['id','error'])
    if (!reply || reply.id!==frame.id) return
    if (Object.hasOwn(reply,'error')) return typeof reply.error==='string' ? reply : undefined
    if (frame.op==='publication_search') {
      const result=exactFields(reply.result,['workspace','release','channels','coverage','items','next_cursor'])
      const channels=exactFields(result?.channels,['text','vector'])
      if (!result || result.workspace!==workspace || result.release!==frame.args.release ||
          !channels || (result.coverage!=='partial' &&
            (result.coverage!=='unknown'||result.items?.length!==0||result.next_cursor!==null)) ||
          !Array.isArray(result.items) || result.items.length>10 ||
          (result.next_cursor!==null && (!hexId(result.next_cursor) || result.items.length!==10 ||
          result.next_cursor===frame.args.cursor))) return
      for (const channel of ['text','vector']) {
        if (channels[channel]===null) continue
        const desc=exactFields(channels[channel],['workspace','release','generation','tokenizer','chunker',
          ...(channel==='vector'?['model','dimensions','distance']:[])])
        if (frame.args.mode!=='hybrid' || !desc || desc.workspace!==workspace || desc.release!==result.release ||
            !releaseId(desc.generation) || !releaseId(desc.tokenizer) || !releaseId(desc.chunker) ||
            (channel==='vector' && (!releaseId(desc.model) || !releaseId(desc.distance) ||
              !Number.isSafeInteger(desc.dimensions) || desc.dimensions<1))) return
      }
      const seen=new Set()
      for (const raw of result.items) {
        const hit=exactFields(raw,['workspace','release','repository','origin','entity','fragment',
          'label','excerpt','reason','score','channel',...(raw?.channel==='exact'?[]:['generation'])])
        if (!hit || hit.workspace!==workspace || hit.release!==result.release || hit.repository!==repository ||
            (frame.args.repository && hit.repository!==frame.args.repository) ||
            (frame.args.origin && hit.origin!==frame.args.origin) || !['code','document','runtime'].includes(hit.origin) ||
            typeof hit.entity!=='string' || !/^(?:0|[1-9][0-9]*)$/.test(hit.entity) ||
            !hexId(hit.fragment) || seen.has(hit.fragment) || !releaseId(hit.label) || !releaseId(hit.reason) ||
            typeof hit.excerpt!=='string' || !hit.excerpt.trim() || !Number.isFinite(hit.score) || hit.score<=0 ||
            new TextEncoder().encode(hit.excerpt).length>4096) return
        if (hit.channel==='exact') {
          if (!hit.excerpt.includes(frame.args.text) || hit.score!==1) return
        } else if (!['text','vector'].includes(hit.channel) || !releaseId(hit.generation) ||
                   channels[hit.channel]?.generation!==hit.generation) return
        seen.add(hit.fragment)
      }
      return {id:frame.id,result}
    }
    if (frame.op==='review_decide') {
      const result=exactFields(reply.result,['job_id'])
      if (!result || !hexId(result.job_id)) return
      return {id:frame.id,result}
    }
    if (frame.op==='review_queue') {
      const result=exactFields(reply.result,['release','candidates','next_cursor'])
      if (!result || result.release!==frame.args.release ||
          !Array.isArray(result.candidates) || !result.candidates.every(item=>typeof item==='string') ||
          (result.next_cursor!==null && !hexId(result.next_cursor))) return
      return {id:frame.id,result}
    }
    if (frame.op==='symbol') {
      const result=exactFields(reply.result,['release','label','location'])
      if (!result || result.release!==frame.args.release ||
          typeof result.label!=='string' || typeof result.location!=='string') return
      return {id:frame.id,result}
    }
    if (frame.op==='compare') {
      const result=exactFields(reply.result,['release','other_release','differences','next_cursor'])
      if (!result || result.release!==frame.args.release || result.other_release!==frame.args.other_release ||
          !Array.isArray(result.differences) || !result.differences.every(item=>typeof item==='string') ||
          (result.next_cursor!==null && !hexId(result.next_cursor))) return
      return {id:frame.id,result}
    }
    return reply
  }
  async function manage(frame, channel) {
      checkActive()
      if (closed || revoked) throw new Error('FORBIDDEN')
      if (channel === 'bindings') {
        const request=exactFields(frame,['id','op','args'])
        const save=request?.op==='binding_save'
        const args=exactFields(request?.args,save
          ? ['workspace','repository','revision','profile','mounts'] : ['workspace','repository'])
        if (bindingsEnabled!==true || !request || (!save && request.op!=='binding_read') ||
            typeof request.id!=='string' || !/^binding-[1-9][0-9]{0,19}$/.test(request.id) ||
            !args || args.workspace!==workspace || args.repository!==repository) throw new Error('BAD_FRAME')
        if (save) {
          if (typeof args.revision!=='string' || typeof args.profile!=='string' || !Array.isArray(args.mounts) ||
              !args.mounts.length || args.mounts.length>128) throw new Error('BAD_FRAME')
          const mounts=args.mounts.map(raw=>{
            const m=exactFields(raw,['slot','repository','branch','commit'])
            if (!m || Object.values(m).some(x=>typeof x!=='string')) throw new Error('BAD_FRAME')
            return Object.freeze(m)
          })
          frame=Object.freeze({...request,args:Object.freeze({...args,mounts:Object.freeze(mounts)})})
        } else frame=Object.freeze({...request,args})
      } else if (channel === 'publication') {
        frame = publicationFrame(frame)
        if (publications !== true || !frame) throw new Error('BAD_FRAME')
      } else if (channel === 'directory') {
        const request=exactFields(frame,['id','op','args'])
        const args=exactFields(request?.args,['workspace','repository','release','path','cursor'])
        if (directoryEnabled !== true || !request || typeof request.id!=='string' ||
            !args || args.workspace!==workspace || args.repository!==repository) throw new Error('BAD_FRAME')
        frame=Object.freeze({...request,args})
        if (!directoryFrame(frame)) throw new Error('BAD_FRAME')
      } else if (channel === 'source') {
        const request=exactFields(frame,['id','op','args'])
        const args=exactFields(request?.args,['workspace','repository','release','honey_id','args'])
        if (sourceEnabled !== true || request?.op !== 'call_source' || typeof request.id!=='string' ||
            !/^source-[1-9][0-9]{0,120}$/.test(request.id) || !args ||
            args.workspace!==workspace || args.repository!==repository ||
            !Array.isArray(args.args) || args.args.length!==3) throw new Error('BAD_FRAME')
        frame=Object.freeze({...request,args:Object.freeze({...args,args:Object.freeze([...args.args])})})
      } else if (frame?.args?.workspace !== workspace || frame.args.repository !== repository ||
          typeof frame.id !== 'string') {
        throw new Error('BAD_FRAME')
      } else if (channel === 'task') {
        if (!/^task-[1-9][0-9]{0,122}$/.test(frame.id) ||
            !['jobs','job_events','job_cancel','job_retry'].includes(frame.op)) throw new Error('BAD_FRAME')
      } else if (frame.op !== 'repository_sync' || !/^sync-[1-9][0-9]{0,122}$/.test(frame.id)) {
        throw new Error('BAD_FRAME')
      }
      let reply
      try {
        reply = channel === 'bindings'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_bindings', {frame})
          : channel === 'publication'
          ? await window.__TAURI_INTERNALS__.invoke('triai_publication', {frame})
          : channel === 'directory'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_directory', {frame})
          : channel === 'source'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_source', {frame})
          : channel === 'task'
          ? await window.__TAURI_INTERNALS__.invoke('triai_repository_task', {frame})
          : await window.__TAURI_INTERNALS__.invoke('triai_repository_sync', {frame})
      } catch (code) {
        checkActive()
        if (closed || revoked) throw new Error('FORBIDDEN')
        if (code === 'BUSY' || (code === 'BAD_FRAME' && channel !== 'source')) return {id: frame.id, error: code}
        if (code === 'NO_RELEASE' && (channel === 'publication' || channel === 'directory'))
          return {id:frame.id,error:code}
        retire()
        throw new Error(denied(code) ? 'FORBIDDEN' : 'UNAVAILABLE')
      }
      // Only a matched business refusal can leave the other capabilities live.
      // A rejected invoke, invalid reply or lost grant still retires the port.
      checkActive()
      if (closed || revoked) throw new Error('FORBIDDEN')
      if (channel === 'source') {
        const failure=exactFields(reply,['id','error'])
        if (failure?.id===frame.id && ['NO_RELEASE','BAD_SOURCE','BUSY'].includes(failure.error)) return failure
        const success=exactFields(reply,['id','result'])
        if (success?.id===frame.id) return success
        retire()
        throw new Error(denied(failure?.error) ? 'FORBIDDEN' : 'BAD_FRAME')
      }
      const scopedRead=channel==='directory' || (channel==='publication' &&
        (frame.op==='review_queue'||frame.op==='publication_search'))
      if (scopedRead && reply?.error==='FORBIDDEN') {
        const refusal=exactFields(reply,['id','error'])
        if (refusal?.id===frame.id && refusal.error==='FORBIDDEN') return refusal
        retire()
        throw new Error('BAD_FRAME')
      }
      if (denied(reply?.error)) {
        retire()
        throw new Error('FORBIDDEN')
      }
      if (channel === 'publication') {
        reply = publicationReply(frame,reply)
      }
      if (reply?.id !== frame.id) {
        retire()
        throw new Error('BAD_FRAME')
      }
      return reply
  }
  Object.defineProperty(window, 'triAIRepositories', { value: Object.freeze({
    protocol, workspace, generation, repositories: Object.freeze([repository]),
    send: frame => manage(frame, 'sync'),
    task: frame => manage(frame, 'task'),
    ...(packaged === true && bindingsEnabled === true ? {bindings: frame => manage(frame, 'bindings')} : {}),
    ...(packaged === true && publications === true ? {publication: frame => manage(frame, 'publication')} : {}),
    ...(sourceEnabled === true ? {source: frame => manage(frame, 'source')} : {}),
    ...(directoryEnabled === true ? {directory: frame => manage(frame, 'directory')} : {}),
    subscribe(fn) {
      if (closed) fn('revoked')
      else observers.add(fn)
      return () => observers.delete(fn)
    }
  }) })
}
