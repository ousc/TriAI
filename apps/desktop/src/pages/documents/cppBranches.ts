// Parse alternative syntactic views, never infer a build configuration.
// Independent blocks share passes. Nested alternatives get disjoint passes
// within the enclosing arm so none of their source ranges are lost.
type Arm={open:number;close:number;start:number;end:number;width:number;children:Arm[][]}
const arm=(start:number,open=start):Arm=>({open,close:start,start,end:start,width:1,children:[]})
const blank=(text:string)=>text.replace(/[^\r\n\t]/g,' ')

export function cppBranches(body:string):string[]{
  if(!/#\s*if/.test(body))return []
  const root=arm(0)
  root.end=body.length
  const stack:Arm[]=[]
  let current=root,terminator='',comment=false
  for(let start=0;start<body.length;){
    let end=start
    do{
      const nl=body.indexOf('\n',end)
      end=nl<0?body.length:nl+1
    }while(end<body.length&&body[end-(body[end-2]==='\r'?3:2)]==='\\')
    // C line splicing precedes comment recognition. Inspect only the
    // logical line; use the original offsets when rendering the views.
    const text=body.slice(start,end).replace(/\\\r?\n/g,'')
    const continuedComment=terminator!==''&&comment
    let prefix=''
    for(let i=0;i<text.length;){
      if(terminator){
        if(!comment)prefix+='@'
        const close=text.indexOf(terminator,i)
        if(close<0)break
        i=close+terminator.length
        terminator=''
        prefix+=' '
        continue
      }
      if(text.startsWith('//',i))break
      if(text.startsWith('/*',i)){
        terminator='*/';comment=true;i+=2;continue
      }
      if(text[i]==='R'&&text[i+1]==='"'){
        const raw=/^R"([^()\s\\]{0,16})\(/.exec(text.slice(i,i+20))
        if(raw){
          terminator=')'+raw[1]+'"';comment=false;i+=raw[0].length;continue
        }
      }
      const ch=text[i++]
      if(ch==='"'||ch==="'"&&!(/[\da-f]/i.test(text[i-2]??'')&&/[\da-f]/i.test(text[i]??''))){
        prefix+='@'
        while(i<text.length){
          if(text[i]==='\\'){i+=2;continue}
          if(text[i++]===ch)break
        }
      }else prefix+=ch
    }
    const op=/^\s*#\s*(if|ifdef|ifndef|elif|elifdef|elifndef|else|endif)\b/.exec(prefix)?.[1]
    if(op){
      // Do not remove just one delimiter of a multiline comment.
      if(continuedComment||terminator)return []
      if(op.startsWith('if')){
        if(stack.length>=128)return []
        stack.push(current)
        const next=arm(end,start)
        current.children.push([next])
        current=next
      }else{
        const parent=stack.at(-1)
        if(!parent)return []
        current.end=start;current.close=end
        const group=parent.children.at(-1)!
        if(op==='endif'){
          parent.width=Math.max(parent.width,group.reduce((n,a)=>n+a.width,0))
          current=parent
          stack.pop()
        }else{
          current=arm(end,start)
          group.push(current)
        }
      }
    }
    start=end
  }
  if(stack.length||!root.children.length||root.width>64||root.width*body.length>32_000_000)return []
  // Each group extends from the opening directive up to the end of #endif.
  // The positions of these delimiters are recorded independently of content.
  function render(node:Arm,pass:number):string{
    let cursor=node.start,out=''
    for(const group of node.children){
      let slot=pass%group.reduce((n,a)=>n+a.width,0)
      const chosen=group.find(a=>{
        if(slot<a.width)return true
        slot-=a.width
        return false
      })!
      const first=group[0],last=group[group.length-1]
      out+=body.slice(cursor,first.open)+blank(body.slice(first.open,chosen.start))
      out+=render(chosen,slot)+blank(body.slice(chosen.end,last.close))
      cursor=last.close
    }
    return out+body.slice(cursor,node.end)
  }
  return Array.from({length:root.width},(_,pass)=>render(root,pass))
}
