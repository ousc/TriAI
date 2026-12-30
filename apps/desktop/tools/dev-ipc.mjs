// Static endpoint candidates only. A channel, descriptor or transaction does
// not identify a live service instance, process generation or delivered call.
const endpoint=/\b(?:[sS]end(?:Message)?Request|transact|[oO]nRemote(?:Message)?Request|onTransact|ipcMain|ipcRenderer|UnixStream|UnixListener|Dial|Listen)\b/
const binder=/^(?:[sS]end(?:Message)?Request|transact)$/
const handler=/^(?:[oO]nRemote(?:Message)?Request|onTransact)$/
const member=new Set(['.','->'])
const identifier=/^[A-Za-z_]\w*$/
const literal=/^(?:u8|[uUL])?(["'])([A-Za-z0-9_.:/@-]{1,256})\1/
const number=/^(?:0[xX][a-fA-F\d]+|0|[1-9]\d*)[uUlL]*\b/
const equals=new Set(['==','===','!=','!=='])
const families=new Map([['transact','Android Binder'],['onTransact','Android Binder']])
const family=op=>families.get(op)??'OpenHarmony IPC'
const channel=(protocol,key,role)=>JSON.stringify([protocol,key,role])

// Reuse the source viewer lexer: comments, nested literals, escapes and line
// offsets follow the same rules as ordinary symbol navigation.
export function extractIPC(path,body,items,sourceTokens){
 if(!endpoint.test(body)||!/\.(?:cj|ets|cc|cpp|cxx|h|hpp|java|kts?|[cm]?[jt]sx?|rs|go)$/i.test(path))return []
 const language=path.split('.').at(-1).toLowerCase()
 const rows=body.split('\n')
 const tokens=sourceTokens(path,body)
 const at=i=>tokens[i]?.name??''
 const raw=i=>{
  const t=tokens[i]
  return t?rows[t.line-1].slice(t.column-1,t.column+269):''
 }
 function value(i){
  if(['u','L','U','u8'].includes(at(i))&&at(i+1)==='#literal')i++
  if(at(i)==='#literal'){
   const key=literal.exec(raw(i))?.[2]
   if(key)return {key,next:i+1}
  }
  if(/^\d$/.test(at(i))){
   const m=number.exec(raw(i))?.[0]
   if(!m)return
   const key=Number(m.replace(/[uUlL]+$/,''))
   if(!Number.isSafeInteger(key)||key>0xffffffff)return
   let j=i+1
   while(tokens[j]?.line===tokens[i].line&&tokens[j].column<tokens[i].column+m.length)j++
   return {key,next:j}
  }
 }
 const constants=new Map(),close=new Map(),stack=[],descriptors=new Set()
 for(let i=0;i<tokens.length;i++){
  const op=at(i)
  if(op==='('||op==='{')stack.push(i)
  if(op===')'||op==='}'){
   const start=stack.pop()
   if(at(start)!==(op===')'?'(':'{'))return []
   close.set(start,i)
  }
  if(op==='DECLARE_INTERFACE_DESCRIPTOR'&&at(i+1)==='('){
   const descriptor=value(i+2)
   if(typeof descriptor?.key==='string'&&at(descriptor.next)===')')descriptors.add(descriptor.key)
  }
  if(op!=='='||!identifier.test(at(i-1))||at(i+1)==='=')continue
  const pos=at(i-2)===':'?i-3:i-1
  const id=at(pos),v=value(i+1)
  const constant=['const','val','let'].includes(at(pos-1))||
   ['constexpr','const','final'].includes(at(pos-2))
  if(constants.has(id)||!constant||!v||![';',',','}'].includes(at(v.next))&&tokens[v.next]?.line===tokens[i].line){
   constants.set(id,undefined)
  }else constants.set(id,v.key)
 }
 const resolve=i=>value(i)??(constants.get(at(i))!==undefined?{key:constants.get(at(i)),next:i+1}:undefined)
 function descriptorAt(i){
  // Only follow a descriptor accessor with a single local macro declaration.
  if(descriptors.size===1){
   if(at(i+1)==='::')i+=2
   if(at(i)==='GetDescriptor'&&at(i+1)==='('&&at(i+2)===')')
    return {key:[...descriptors][0],next:i+3}
  }
  return resolve(i)
 }
 const result=[]
 function emit(i,role,protocol,key){
  const {name,line,column}=tokens[i]
  result.push({name,line,column,language,role,protocol,symbol:key})
 }
 // Resolve a parcel write in the same lexical block. Reassignment, another
 // send, or an unmatched nested scope breaks this limited local data flow.
 function sender(i){
  const code=resolve(i+2)
  if(typeof code?.key!=='number'||at(code.next)!==',')return
  const data=at(code.next+1)
  if(!identifier.test(data)||at(code.next+2)!==',')return
  for(let j=i-1;j>=0&&i-j<512;j--){
   if(at(j)==='}'){
    let start=j-1
    while(start>j-20&&start>=0&&!['{','}'].includes(at(start)))start--
    if(at(start)==='{'&&at(start-1)===')'&&at(start+1)==='return'){j=start;continue}
   }
   if(['{','}'].includes(at(j))||binder.test(at(j)))break
   if(at(j)!==data)continue
   if(at(j+1)==='=')break
   if(!member.has(at(j+1))||!['writeInterfaceToken','WriteInterfaceToken'].includes(at(j+2))||at(j+3)!=='(')continue
   const descriptor=descriptorAt(j+4)
   if(typeof descriptor?.key==='string'&&at(descriptor.next)===')')
    emit(i,'import',family(at(i)),descriptor.key+' #'+code.key)
   break
  }
 }
 function receiver(i){
  const params=close.get(i+1)
  if(!params)return
  let start=params+1
  while(start<params+24&&tokens[start]&&!['{',';','}'].includes(at(start)))start++
  if(at(start)!=='{'||!close.has(start))return
  const end=close.get(start)
  const args=[]
  for(let j=i+2;j<params&&args.length<2;j++){
   let id
   while(j<params&&at(j)!==','){
    if(identifier.test(at(j))&&at(j-1)!==':')id=at(j)
    if(at(j)===':'){while(j<params&&at(j)!==',')j++;break}
    j++
   }
   args.push(id)
  }
  const [code,data]=args
  if(!code||!data)return
  let descriptor
  for(let j=start+1;j<end;j++){
   if(at(j)===data&&member.has(at(j+1))&&at(j+3)==='('){
    const method=at(j+2)
    if(method==='enforceInterface'&&at(i)==='onTransact'){
     const token=resolve(j+4)
     if(token&&at(token.next)===')')descriptor=token.key
    }
    if(['readInterfaceToken','ReadInterfaceToken'].includes(method)&&at(j+4)===')'){
     let k=j+5,comparison=''
     while(k<j+8&&['!','='].includes(at(k)))comparison+=at(k++)
     const token=descriptorAt(k)
     if(equals.has(comparison)&&token&&[')',';'].includes(at(token.next)))descriptor=token.key
    }
   }
   if(typeof descriptor!=='string'||at(j)!=='switch'||at(j+1)!=='('||at(j+2)!==code||at(j+3)!==')'||at(j+4)!=='{')continue
   const stop=close.get(j+4)
   for(let k=j+5;k<stop;k++){
    if(at(k)==='{'){k=close.get(k);continue}
    if(at(k)!=='case')continue
    const transaction=resolve(k+1)
    if(typeof transaction?.key==='number'&&at(transaction.next)===':')
     emit(k,'export',family(at(i)),descriptor+' #'+transaction.key)
   }
   j=stop
  }
 }
 for(let i=0;i<tokens.length;i++){
  if(at(i+1)!=='(')continue
  const op=at(i),owner=at(i-2)
  if(handler.test(op)){receiver(i);continue}
  if(binder.test(op)&&member.has(at(i-1))){sender(i);continue}
  if(!['.','::'].includes(at(i-1)))continue
  const arg=resolve(i+2)
  if(typeof arg?.key!=='string'||![')',','].includes(at(arg.next)))continue
  const call=owner+'.'+op
  if(/^([cm]?[jt]sx?)$/.test(language)){
   if(call==='ipcRenderer.invoke'||call==='ipcRenderer.send')
    emit(i,'import',op==='invoke'?'Electron invoke':'Electron send',arg.key)
   if(call==='ipcMain.handle'||call==='ipcMain.on')
    emit(i,'export',op==='handle'?'Electron invoke':'Electron send',arg.key)
  }
  if(language==='rs'&&at(i-1)==='::'&&arg.key.startsWith('/')&&['UnixStream.connect','UnixListener.bind'].includes(call))
   emit(i,op==='bind'?'export':'import','Unix stream',arg.key)
  if(language==='go'&&['net.Dial','net.Listen'].includes(call)&&arg.key==='unix'&&at(arg.next)===','){
   const path=resolve(arg.next+1)
   if(typeof path?.key==='string'&&path.key.startsWith('/')&&at(path.next)===')')
    emit(i,op==='Listen'?'export':'import','Unix stream',path.key)
  }
 }
 return result
}

export function* ipcLinks(active,other){
 if(!active?.ipc?.length||!other?.ipc?.length)return
 const peers=new Map()
 for(const endpoint of other.ipc){
  const key=channel(endpoint.protocol,endpoint.symbol,endpoint.role)
  if(!peers.has(key))peers.set(key,[])
  peers.get(key).push(endpoint)
 }
 for(const here of active.ipc){
  for(const peer of peers.get(channel(here.protocol,here.symbol,here.role==='import'?'export':'import'))??[]){
   if(here.role===peer.role)continue
   const outgoing=here.role==='import'
   yield {direction:outgoing?'outgoing':'incoming',kind:'IPC',evidence:'candidate',
    symbol:here.protocol+' · '+here.symbol,sourceLine:outgoing?here.line:peer.line,line:outgoing?peer.line:here.line}
  }
 }
}
