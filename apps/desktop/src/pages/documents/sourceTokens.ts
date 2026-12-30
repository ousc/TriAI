export type SourceToken={name:string;line:number;column:number}

// Use source offsets rather than rendered tokens. Keep a non-identifier barrier
// across literals so e.g. a quoted value cannot become a function prefix.
export function sourceTokens(path:string,body:string,status?:{truncated:boolean}):SourceToken[]{
  function overflow(){if(status)status.truncated=true;return []}
  if(body.length>2_000_000)return overflow()
  const cpp=/\.(?:c|cc|cxx|cpp|c\+\+|h|hh|hpp|hxx|m|mm|inl|ipp|tpp|ixx|cppm)$/i.test(path)
  const rust=/\.rs$/i.test(path),cj=/\.cj$/i.test(path)
  const script=/\.(?:ets|[cm]?[jt]sx?)$/i.test(path)
  const hash=/\.(?:pyi?|sh|rb|pl|ya?ml|toml|bash|zsh|ps1|r)$/i.test(path)
  const nested=rust||cj||/\.(?:kts?|swift|scala)$/i.test(path)
  const token=/\s+|[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*|::|->|=>|[\s\S]/uy
  const parts:SourceToken[]=[]
  let pos=0,line=1,start=0
  function advance(end:number){
    while(pos<end)if(body[pos++]==='\n'){line++;start=pos}
  }
  function skipLine(){
    let end=body.indexOf('\n',pos)
    while(cpp&&end>=0&&body[end-(body[end-1]==='\r'?2:1)]==='\\')end=body.indexOf('\n',end+1)
    advance(end<0?body.length:end+1)
  }
  function until(marker:string,from:number){
    const end=body.indexOf(marker,from)
    return end<0?body.length:end+marker.length
  }
  while(pos<body.length){
    const ch=body[pos],next=body[pos+1]
    if(ch==='/'&&next==='/'||ch==='#'&&(hash||/\.php$/i.test(path)&&next!=='['||cpp&&parts.at(-1)?.line!==line)||
       ch==='-'&&next==='-'&&/\.(sql|lua)$/i.test(path)){
      skipLine();continue
    }
    if(ch==='/'&&next==='*'){
      let depth=1,i=pos+2
      while(i<body.length&&depth){
        if(nested&&body.startsWith('/*',i)){depth++;i+=2}
        else if(body.startsWith('*/',i)){depth--;i+=2}
        else i++
      }
      advance(i);continue
    }
    if(ch==='<'&&body.startsWith('<!--',pos)){advance(until('-->',pos+4));continue}
    if(parts.length>=200000)return overflow()
    let end=0
    if(cpp&&/[RuUL]/.test(ch)){
      const raw=/^(?:u8|u|U|L)?R"([^()\s\\]{0,16})\(/.exec(body.slice(pos,pos+22))
      if(raw)end=until(')'+raw[1]+'"',pos+raw[0].length)
    }
    if(rust&&(ch==='r'||ch==='b')||cj&&ch==='#'){
      const raw=(rust?/^b?r(#{0,255})"/:/^(#{1,255})["']/).exec(body.slice(pos,pos+259))
      if(raw)end=until(raw[0].slice(-1)+raw[1],pos+raw[0].length)
    }
    if(!end&&(ch==='"'||ch==="'"||ch==='\x60')){
      // Lifetimes are not Rust character literals.
      if(rust&&ch==="'"&&/^'[_\p{ID_Start}]/u.test(body.slice(pos,pos+3))&&body[pos+2]!=="'"){
        advance(pos+1);continue
      }
      const marker=!cpp&&body.startsWith(ch.repeat(3),pos)?ch.repeat(3):ch
      end=pos+marker.length
      while(end<body.length){
        if(body[end]==='\\'&&!(ch==='\x60'&&/\.go$/i.test(path))){end=Math.min(body.length,end+2);continue}
        if(body.startsWith(marker,end)){end+=marker.length;break}
        end++
      }
    }
    if(!end&&script&&ch==='/'&&(!parts.length||['=',':','(','[',',','!','return','=>',';'].includes(parts.at(-1)!.name))){
      let bracket=false
      for(let j=pos+1;j<body.length&&body[j]!=='\n';j++){
        if(body[j]==='\\')j++
        else if(body[j]==='[')bracket=true
        else if(body[j]===']')bracket=false
        else if(!bracket&&body[j]==='/'){end=j+1;break}
      }
    }
    if(end){
      parts.push({name:'#literal',line,column:pos-start+1})
      advance(end);continue
    }
    token.lastIndex=pos
    const name=token.exec(body)?.[0]
    if(!name)return []
    if(!/^\s/.test(name))parts.push({name,line,column:pos-start+1})
    advance(pos+name.length)
  }
  return parts
}
