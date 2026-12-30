// Syntax recovery only. Keep offsets in the original source, including CRLF.
// Never erase arbitrary upper-case tokens: many are genuine types or calls.
const modifiers = new Set([
  'MRT_EXPORT','MRT_OPTIONAL_BRANCH_PROTECT_NONE','MRT_OPTIONAL_DISABLE_TAIL_CALL',
  'ALWAYS_INLINE','ATTRIBUTE_WEAK','ATTR_COLD','ATTR_HOT','ATTR_NO_INLINE',
  'ATTR_NO_SANITIZE_ADDRESS','ATTR_UNUSED','ATTR_WARN_UNUSED','MICROFUZZ_API',
  'SANCOV_CALLBACK','MRT_INLINE','MRT_STATIC_INLINE','WINAPI','__thread'
])
const keywords = new Map([['MRT_INLINE','inline'],['MRT_STATIC_INLINE','static inline']])
// Protect literals, comments and logical preprocessing lines before considering names.
const tokens = /^[ \t]*#(?:\\\r?\n|[^\r\n])*|\/\*[\s\S]*?(?:\*\/|$)|\/\/(?:\\\r?\n|[^\r\n])*|(?:u8|[uUL])?R"([^\s()\\]{0,16})\([\s\S]*?\)\1"|"(?:\\(?:\r\n|[\s\S])|[^"\\\r\n])*"|(?<!\w)'(?:\\(?:\r\n|[\s\S])|[^'\\\r\n])*'|[\w$]+|[^\s]/gm

export function normalizeCpp(body:string):string {
  const out:string[]=[]
  let cursor=0,previous='',depth=0,comma=false
  function replace(start:number,size:number,text=''){
    out.push(body.slice(cursor,start),text.padEnd(size))
    cursor=start+size
  }
  for(const match of body.matchAll(tokens)){
    const token=match[0],start=match.index!
    if(start<cursor)continue
    if(token.trimStart().startsWith('#')){
      // GNU named variadics use args... where the portable syntax expects ...
      const named=/^[ \t]*#[ \t]*define[ \t]+\w+\((?:[ \t]*\w+[ \t]*,)*[ \t]*(\w+)(?=[ \t]*\.\.\.[ \t]*\))/.exec(token)
      if(named)replace(start+named[0].length-named[1].length,named[1].length)
      continue
    }
    if(token.startsWith('//')||token.startsWith('/*'))continue
    const after=start+token.length
    if(depth){
      if(token==='(')depth++
      else if(token===')'&&--depth===0)replace(start,1,';')
      else if(token===','&&depth===1&&!comma){replace(start,1,'=');comma=true}
    }else if((token==='DECLARE_TYPE_INFO'||token==='DECLARE_TYPE_TEMPLATE'||token==='DECLARE_REFLECT_INFO')&&
        /^\(\s*[A-Za-z_]\w*\s*,\s*\(\((?:TypeInfo|TypeTemplate|ReflectInfo)\)\s*\{/.test(body.slice(after,after+160))){
      // These declaration macros include the trailing semicolon.
      replace(start,token.length+1,token==='DECLARE_TYPE_INFO'?'TypeInfo':token==='DECLARE_REFLECT_INFO'?'ReflectInfo':'TypeTemplate')
      depth=1
      comma=false
    }else if(token==='CANGJIE_RT_API_DECLS_BEGIN'||token==='CANGJIE_RT_API_DECLS_END'){
      if(/^\s*$/.test(body.slice(body.lastIndexOf('\n',start-1)+1,start))&&/^[ \t]*(?:\r?\n|$)/.test(body.slice(after)))replace(start,token.length)
    }else if(token==='const'&&previous==='new'&&/^\s+char\s*\*?\s*\[/.test(body.slice(after))){
      // tree-sitter-cpp cannot parse cv-qualified array new-expressions.
      replace(start,token.length)
      const pointer=/^\s+char\s*\*/.exec(body.slice(after))
      if(pointer)replace(after+pointer[0].length-1,1)
    }else if(token==='ATOMIC_OPERATIONS'&&previous==='{'&&/^#[ \t]*define[ \t]+ATOMIC_OPERATIONS\(/m.test(body)){
      // A local token-pasting macro instantiates a family of members. Preserve
      // original identifiers, without inventing declarations for generated names.
      const args=/^\((\w+), +(\d+)\)(?=\s*\})/.exec(body.slice(after))
      if(args)replace(after,args[0].length,'<'+args[1]+','+args[2]+'>;')
    }else if(token==='template'&&/^\s+(?:class|struct)\s+[\w:]+\s*<[\w:, \t]+>\s*;/.test(body.slice(after))){
      // Keep the specialized class name and its actual type arguments.
      replace(start,token.length)
    }else if(token==='static'&&/^\s+\w+\s*\(\s*\w+\s+\w+\s*\[[\w\s]*\](?:\[[\w\s]*\])*\s*\)\s*\{/.test(body.slice(after))){
      // Legacy C permits implicit int as the sole type of a static function.
      replace(start,token.length,'int')
    }else if(token==='va_arg'){
      // Builtin type operands are not expressions. Leave non-builtin names intact.
      const builtin=/^\(\s*\w+(,\s*(?:(?:unsigned|signed|long|short|const)\s+)*(?:int|long|char|double|float|void)\s*\**\s*)\)/.exec(body.slice(after))
      if(builtin)replace(after+builtin[0].indexOf(','),builtin[1].length,builtin[1].replace(/[^\r\n\t]/g,' '))
    }else if(token==='VLOG'){
      // Statement-style logging macros can end without a trailing semicolon.
      const invocation=/^\(\w+,[ \t]*"(?:\\.|[^"\\\r\n])*",[ \t]*\w+\)[ \t]*\r?\n(?=[ \t]+(?:default:|case\s|\}))/.exec(body.slice(after))
      if(invocation)replace(after+invocation[0].length,1,';')
    }else if(token==='__attribute__'){
      const attr=/^\(\((?:unused|__unused__|__noinline__|noinline|tls_model\("[\w-]+"\))\)\)/.exec(body.slice(after))
      if(attr&&attr[0].includes('tls_model')){
        // Standard attribute delimiters leave the original string and offsets intact.
        replace(start,token.length+2,'[[')
        replace(after+attr[0].length-2,2,']]')
      }else if(attr)replace(start,token.length+attr[0].length)
    }else if(token==='DULINK_FOR_EACH_ITEM'&&/^\(\s*\w+\s*,\s*&?[\w.]+\s*\)\s*\{/.test(body.slice(after))){
      // Project the iteration as a for statement, retaining both operands.
      replace(start,token.length+1,'for(;;')
    }else if(token==='struct'&&previous===','&&/\b(?:LINK|DULINK)_ENTRY\(\s*[.\w>-]+\s*,\s*$/.test(body.slice(Math.max(0,start-128),start))){
      replace(start,token.length)
    }else if(token==='ElfW'&&/^\(\w+\)/.test(body.slice(after))){
      const close=body.indexOf(')',after)
      replace(start,token.length+1)
      replace(close,1)
    }else if(/^(?:LIBCANGJIE_(?:RUNTIME|CJTHREAD_TRACE)|PRI[diouxX](?:PTR|MAX|8|16|32|64))$/.test(token)&&
        (previous.endsWith('"')||/^\s*"/.test(body.slice(after)))){
      replace(start,token.length)
    }else if(previous==='struct'||previous==='class'||previous==='union'){
      if(token==='ATTR_PACKED'){
        const alignment=/^\([ \t]*\d+[ \t]*\)(?=\s+\w)/.exec(body.slice(after))
        if(alignment)replace(start,token.length+alignment[0].length)
      }else if((token==='TYPE_INFO_ATTRS'||token==='EXTENSION_DATA_ATTRS')&&/^\s+\w/.test(body.slice(after)))replace(start,token.length)
    }else if(modifiers.has(token)&&previous!=='.'&&body.slice(Math.max(0,start-2),start)!=='::'&&body.slice(Math.max(0,start-2),start)!=='->'&&
        /^\s*(?:[A-Za-z_~]|\*)/.test(body.slice(after))){
      replace(start,token.length,keywords.get(token))
    }
    previous=token
  }
  return cursor?out.join('')+body.slice(cursor):body
}
