export type ExtractedSymbol={line:number;column:number;symbol:string;kind:'declaration'|'call';provenance?:'archive'|'syntax'|'tree-sitter';indexed?:boolean}
export type FileEntry = { pendingSymbols?:boolean; symbols?:ExtractedSymbol[]; name: string; md: string; digest: string }
export type Fragment = {
  title: string
  line: number
  level: number
  id: string
  body: string
  name: string
  num: string
  end: number
  snippet: string
}
export async function entry(name: string, md: string): Promise<FileEntry> {
  const bytes = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(md))
  const digest = Array.from(new Uint8Array(bytes), (v) => v.toString(16).padStart(2, '0')).join('')
  return { name, md, digest }
}
// One transaction covers the entire selection. A second window cannot replace newer text.
export function library(scope: string, files: FileEntry[] = [], previous?: string): Promise<FileEntry[]> {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open('triai-local-markdown:' + scope, 1)
    open.onupgradeneeded = () => open.result.createObjectStore('documents', { keyPath: 'name' })
    open.onerror = () => reject(open.error)
    open.onsuccess = () => {
      const db = open.result
      const tx = db.transaction('documents', files.length ? 'readwrite' : 'readonly')
      const store = tx.objectStore('documents')
      let rows: FileEntry[] = []
      tx.onabort = () => {
        db.close()
        reject(new Error('保存冲突'))
      }
      tx.oncomplete = () => {
        db.close()
        resolve(rows)
      }
      const request = store.getAll()
      request.onsuccess = () => {
        rows = request.result
        for (const file of files) {
          const old = rows.find((x) => x.name === file.name)
          if (old?.digest === file.digest) continue
          if (old?.digest !== previous) {
            tx.abort()
            return
          }
          store.put(file)
          rows = [file, ...rows.filter((x) => x.name !== file.name)]
        }
      }
    }
  })
}
type Language = 'zh' | 'en'
const unquote = (line: string) => line.replace(/^(?:[ \t]*>[ \t]?)+/, '').trim()
const opening = /^(~{3,}|\x60{3,})/
function closes(line: string, fence: string) {
  return line.startsWith(fence) && !line.slice(fence.length).split('').some(c=>c!==fence[0])
}

// Classify before filtering so a literal directive inside a fenced example is inert.
// Positions in this projection are always offsets in the original Git blob.
function layout(lines: string[]) {
  const blocks: { start: number; end: number; lang: Language }[] = []
  const code = new Set<number>()
  let fence = '', pending: { start: number; lang: Language } | undefined
  lines.forEach((raw, i) => {
    const text = unquote(raw)
    if (fence) {
      code.add(i)
      if (closes(text, fence)) fence = ''
      return
    }
    fence = text.match(opening)?.[1] ?? ''
    if (fence) code.add(i)
    else if (text === ':::en' || text === ':::zh') pending = {start:i,lang:text === ':::en' ? 'en':'zh'}
    else if (pending && text === ':::') {
      if (i > pending.start + 1) blocks.push({...pending, end:i})
      pending = undefined
    }
  })
  return {blocks, code}
}
export function hasEnglish(md: string) {
  if (!md.includes(':::en') && !md.includes(':en{')) return false
  const lines=md.split(/\r?\n/)
  const {blocks,code}=layout(lines)
  return blocks.some(b=>b.lang==='en') || lines.some((line,i)=>!code.has(i)&&hasInlineEnglish(line))
}

// Ignore directives shown in inline code examples, including multi-backtick spans.
const codeSpan = /(`+)(?:(?!\1).)*?\1/g
function hasInlineEnglish(line:string) {
  return line.includes(':en{') && /:en\{.+?\}:/.test(line.replace(codeSpan,''))
}
function inline(line: string, lang: Language) {
  if (!line.includes(':en{') && !line.includes(':zh{')) return line
  const protectedSpans:string[]=[]
  const projected=labels(line.replace(codeSpan, value=>'\0'+(protectedSpans.push(value)-1)+'\0'),lang)
  return projected.replace(/\0(\d+)\0/g,(text,index)=>protectedSpans[index]??text)
}
function labels(line: string, lang: Language) {
  // A paired translation in a link is scoped to that label, not the whole list item.
  line=line.replace(/\[([^\[\]]+?):en\{(.*?)\}:\](?=\(|\[)/g,
    (text,zh,en)=>zh.includes(':zh{')?text:'['+(lang==='en'?en:zh)+']')
  const title = line.match(/^(#{1,6}\s+)(.+?):en\{(.*?)\}:\s*$/)
  if (title && !title[2].includes(':zh{')) return title[1] + (lang==='en'?title[3]:title[2])
  return line.replace(/:(en|zh)\{(.*?)\}:/g, (_, key, text) => key===lang ? text : '')
}

// MarkIt fence rules group adjacent line numbers before the language suffix.
// Keep ranges as intervals to avoid allocating anything based on a supplied index.
function fenceRules(line: string, lang: Language) {
  const match = line.match(/\s+\[([\d.,=:a-z]+)\]\s*$/)
  const omit: [number,number][] = []
  if (!match || !/:(en|zh)\]/.test(match[0])) return {line, omit}
  let group: [number,number][] = []
  for (const rule of match[1].split(',')) {
    const range = rule.match(/^(\d+)(?:\.\.(=?)(\d+))?(?::(zh|en))?$/)
    if (!range) return {line, omit:[]}
    const from = Number(range[1])
    group.push([from,range[3]?Number(range[3]) + Number(range[2]==='='):from+1])
    if (range[4]) {
      if (range[4]!==lang) omit.push(...group)
      group=[]
    }
  }
  return {line:line.slice(0,match.index), omit}
}

function project(lines:string[], lang:Language, chapter:boolean, translations:Map<number,number>) {
  const {code,blocks}=layout(lines)
  const result:(string|undefined)[]=lines.slice()
  if (!chapter && !blocks.length && !lines.some((line,i)=>!code.has(i)&&hasInlineEnglish(line))) return result
  let priorEnd=-1
  for (const {start,end,lang:key} of blocks) {
    result[start]=result[end]=undefined
    if (key!==lang) result.fill(undefined,start+1,end)
    if (key==='en') {
      // A translation replaces its immediately preceding paragraph/list item.
      let last=start-1
      while (last>priorEnd && !unquote(lines[last])) last--
      let first=last+1
      for (let n=last;n>priorEnd;n--) {
        const text=unquote(lines[n])
        if (!text || code.has(n) || /^(?:#{1,6}\s|\||\$\$|---+$)/.test(text)) break
        first=n
        if (/^(?:[-+*]|(?:\d+|[a-zA-Z])[.)])\s+/.test(text)) break
      }
      if(first<=last){
        if(lang==='en'){
          result.fill(undefined,first,start)
          for(let line=first;line<=last;line++)translations.set(line+1,start+2)
        }else{
          for(let line=start+1;line<end;line++)translations.set(line+1,last+1)
        }
      }
    }
    priorEnd=end
  }
  let fence='', open=0, omit:[number,number][]=[]
  lines.forEach((raw,i)=>{
    if (result[i]===undefined) return
    if (!code.has(i)) { result[i]=inline(raw,lang); return }
    const text=unquote(raw)
    if (!fence) {
      fence=text.match(opening)?.[1]??''
      open=i
      const rules=fenceRules(raw,lang)
      omit=rules.omit
      result[i]=rules.line
    } else if (closes(text,fence)) fence=''
    else if (omit.some(([a,b])=>i-open>=a && i-open<b)) result[i]=undefined
  })
  return result
}

export function parse({ name, md, digest }: FileEntry, language: Language='zh') {
  const num =
    name
      .split('/')
      .pop()!
      .match(/^Chapter_(\d+|Appendix)_.*\.md$/i)?.[1]
      ?.replace('Appendix', 'BNF') || ''
  const lines = md.split(/\r?\n/),
    parts: Fragment[] = []
  let fence = '',
    part: Fragment
  function start(title: string, line: number, level: number) {
    part = { title, line, level, id: name + '#L' + line, end: line, snippet: '', body: '', name, num }
    parts.push(part)
  }
  const translations=new Map<number,number>()
  const projected=project(lines,language,!!num,translations)
  projected.forEach((t, i) => {
    if (t===undefined) return
    const h = !fence && t.match(/^(#{1,6})\s+(.+)/)
    if (h) start(h[2].trim(), i + 1, h[1].length)
    if (!part && !t.trim()) return
    if (!part) start(name, i + 1, 1)
    if (fence) {
      if (closes(unquote(t),fence)) fence = ''
    } else fence = unquote(t).match(opening)?.[1] || ''
    part.body += t + '\n'
  })
  if (!parts.length) start(name, 1, 1)
  parts.forEach((x, i) => {
    x.end = parts[i + 1]?.line - 1 || lines.length
    x.snippet =
      x.body
        .replace(/^#+ .*\n/, '')
        .trim()
        .slice(0, 145) || name
  })
  return { name, md, digest, num, lines, parts, projected, translations }
}
