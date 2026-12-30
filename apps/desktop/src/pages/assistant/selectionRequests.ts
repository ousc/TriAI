// Some ACP clients emit adjacent tool blocks in the same turn. Only pure
// selection reads can be grouped. A mixed request is rejected before any call.
const reads=new Set(['capabilities','source.search','source.targets','source.inspect','source.read','source.links','source.relations','source.discover','source.list'])
export function selectionRequests(text:string){
 const body=text.trim()
 if(body.length>17000)return
 const out:string[]=[]
 let cursor=0
 const block=/```triai_desktop[ \t]*\r?\n([\s\S]{1,4096}?)\r?\n[ \t]*```\s*/gy
 while(cursor<body.length){
  const match=block.exec(body)
  if(!match||match[1].includes('```')||out.length===4)return
  cursor=block.lastIndex
  let request
  try{request=JSON.parse(match[1])}catch{return}
  if(!request||!reads.has(request.action)||!request.args||typeof request.args!=='object'||
     Array.isArray(request.args)||Object.keys(request).some(k=>k!=='action'&&k!=='args'))return
  out.push(match[1])
 }
 return out.length>0?out:undefined
}
