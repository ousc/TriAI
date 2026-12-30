import {renderDocument} from './renderClient'
import { useEffect, useMemo, useState, type ReactNode } from 'react'
import DOMPurify from 'dompurify'
import { sourceTargets, type ArchiveSymbol, type Word } from './sourceTargets'

// Keep only the packaged light theme. Never pass document-supplied CSS through.
export function cleanCode(html: string) {
  const tree = DOMPurify.sanitize(html, {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS: 'p h1 h2 h3 h4 h5 h6 a blockquote br hr pre code span div em strong b i kbd del s sub sup ul ol li table tbody thead tr th td tfoot details summary mark math semantics mrow msup msub msubsup mi mn mo mtext ms mfrac mroot msqrt mspace mtable mtr mtd munder mover munderover menclose mpadded mphantom mstyle mmultiscripts mprescripts none svg path line polyline polygon rect circle ellipse g defs marker lineargradient radialgradient stop text tspan title desc clippath'.split(' '),
    ALLOWED_ATTR: ['href','class','start','colspan','rowspan','style','display','mathvariant','stretchy','fence','separator','accent','linethickness','columnalign','rowalign','width','height','viewBox','viewbox','preserveaspectratio','transform','points','d','x','y','x1','x2','y1','y2','dx','dy','r','cx','cy','rx','ry','fill','stroke','stroke-width','stroke-linecap','stroke-dasharray','stroke-linejoin','opacity','text-anchor','dominant-baseline','font-size','font-weight','marker-end','marker-start','markerheight','markerwidth','refx','refy','orient','offset','stop-color','id'],
    ALLOW_DATA_ATTR: false, ALLOW_ARIA_ATTR: false,
  })
  if (!tree) return document.createDocumentFragment()
  tree.querySelectorAll('.codehl-theme-dark').forEach(n => n.remove())
  // MathTeX emits equivalent presentation MathML, TeX annotations and HTML.
  // Keep just the first presentation child so the formula is read once.
  tree.querySelectorAll('.mathtex').forEach(n => {
    const math = n.querySelector('math')
    if (math) n.replaceChildren(math)
  })
  tree.querySelectorAll('math semantics').forEach(n => {
    if (n.firstElementChild) n.replaceWith(n.firstElementChild)
  })
  // Mermaid SVG is displayed as an isolated image, never as live document DOM.
  // Retain only internal references such as arrow markers, no external paint.
  tree.querySelectorAll('svg').forEach(svg => {
    if (!svg.closest('.mermaid4cj-container')) { svg.remove(); return }
    for (const el of [svg,...svg.querySelectorAll('*')]) {
      // Keep mermaid4cj theme tokens and literal presentation values only.
      const safeStyle = (el.getAttribute('style') ?? '').split(';').filter(decl =>
        /^\s*(?:--_[a-z]+|fill|stroke|stroke-width|opacity|rx|ry|font-size|font-weight|text-anchor)\s*:\s*(?:var\(--(?:mmd-[a-z-]+|_[a-z]+)(?:,\s*(?:#[0-9a-f]{3,8}|[\d.]+(?:px)?))?\)|#[0-9a-f]{3,8}|[\d.]+(?:px)?|none|middle|bold)\s*$/i.test(decl))
      for (const attr of Array.from(el.attributes)) {
        if (['style','href','class'].includes(attr.name) ||
            (/url|\\/i.test(attr.value) && !/^url\(#[\w.-]+\)$/.test(attr.value)))
          el.removeAttribute(attr.name)
      }
      if (safeStyle.length) el.setAttribute('style',safeStyle.join(';'))
    }
    const image=document.createElement('img')
    image.alt='Mermaid'
    image.src='data:image/svg+xml;charset=utf-8,'+encodeURIComponent(new XMLSerializer().serializeToString(svg))
    svg.replaceWith(image)
  })
  tree.querySelectorAll('[id]').forEach(el=>el.removeAttribute('id'))
  tree.querySelectorAll('[href]:not(a)').forEach(el=>el.removeAttribute('href'))
  tree.querySelectorAll<HTMLElement>('[style]').forEach(n => {
    const color = n.getAttribute('style')?.match(/(?:^|;)\s*color:\s*(#[a-f0-9]{6})\s*(?:;|$)/i)?.[1]
    n.removeAttribute('style')
    if (color && n.matches('pre.codehl code span.codehl-token')) {
      // Property names and literal strings share the string scope in codehl.
      n.style.color = /-support-type-property-name-json(?:-|$)/.test(n.className) ? '#0451a5' : color
    }
  })
  return tree
}

import {paintSource,type Paint} from './paintClient'

// CodeHL flattens its scope stack into a single codehl-… class. A comment
// can contain other scopes (e.g. documentation tags); ignore the entire run.
function nonCode(node:ChildNode) {
  return node instanceof HTMLElement && node.classList.contains('codehl-token') &&
    Array.from(node.classList).some(scope=>scope.startsWith('codehl-') &&
      /-(?:comment|string|regexp|keyword|numeric|character)(?:-|$)/i.test(scope))
}

// The source, not a grammar's token boundaries, determines identifier spans.
// Preserve UTF-16 offsets even when one name crosses several paint runs.
function renderLine(text:string, paint:Paint[] | undefined, identifiers?:Word[]) {
  let index=0
  function slice(from:number, to:number): ReactNode {
    if (!paint?.length) return text.slice(from,to)
    const parts: ReactNode[]=[]
    while (from < to && index < paint.length) {
      const run=paint[index]
      const end=Math.min(run.end,to)
      const value=text.slice(from,end)
      if (value) parts.push(run.color ? <span style={{color:run.color}} key={from}>{value}</span> : value)
      if (end===run.end) index++
      from=end
    }
    if (from<to) parts.push(text.slice(from,to))
    return parts
  }
  if (!identifiers?.length) return slice(0,text.length)
  const parts:ReactNode[]=[]
  let from=0
  for (const {name:symbol,column,origin} of identifiers) {
    const start=column-1
    if(start<from || !text.startsWith(symbol,start))continue
    if(start>from)parts.push(slice(from,start))
    from=start+symbol.length
    const first=index
    const content=slice(start,from)
    // Only suppress a name when a blocked paint run overlaps its range.
    let blocked=false
    for(let i=first;paint && i<paint.length;i++){
      if(paint[i].blocked){blocked=true;break}
      if(paint[i].end>=from)break
    }
    parts.push(blocked ? content : <span key={'id'+start} data-identifier={symbol} data-column={column} data-symbol-origin={origin}
      role="button" tabIndex={0}>{content}</span>)
  }
  if (from<text.length) parts.push(slice(from,text.length))
  return parts
}

export function useCode(name: string, lines: string[], interactive=false, symbols?:readonly ArchiveSymbol[]) {
  const [result, set] = useState<{ lines: string[]; rows: Paint[][] }>()
  useEffect(() => {
    const filename = name.split('/').pop()?.toLowerCase()
    const ext = filename === 'cmakelists.txt' || filename?.endsWith('.cmake.in') ? 'cmake' : filename?.split('.').pop()
    if (!ext || !/^[a-z0-9+#-]+$/.test(ext)) return
    let detach: (()=>void)|undefined
    let cancelFallback:(()=>void)|void
    function apply(rows:Paint[][]){
      // Painting replaces text nodes. Defer while copying, then apply the same result.
      function paintWhenIdle(){
        const selected=window.getSelection()
        const anchor=selected?.anchorNode
        if (selected && !selected.isCollapsed && (anchor instanceof Element?anchor:anchor?.parentElement)?.closest('.rawdoc')) {
          document.addEventListener('selectionchange',paintWhenIdle)
          detach=()=>document.removeEventListener('selectionchange',paintWhenIdle)
          return
        }
        detach?.()
        set({lines,rows})
      }
      paintWhenIdle()
    }
    const cancel=paintSource(name,lines,rows=>{
      if(rows)return apply(rows)
      const lang = ext === 'ets' ? 'typescript' : ext
      const source = lines.join('\n')
      let fence = '```'
      for (const m of source.matchAll(/^`{3,}/gm)) {
        if (m[0].length >= fence.length) fence = m[0] + '`'
      }
      const input = fence + lang + '\n' + source + '\n' + fence
      cancelFallback=renderDocument(input,html => {
        if (!html) return
        const elements = cleanCode(html).querySelectorAll<HTMLElement>('pre.codehl code .codehl-line')
        const rows = Array.from(elements, (el, index) => {
          if (el.textContent !== lines[index]) return []
          let end=0
          return Array.from(el.childNodes, node => {
            end+=node.textContent?.length ?? 0
            return {end,blocked:nonCode(node),color:node instanceof HTMLElement ? node.style.color : ''}
          })
        })
        apply(rows)
      })
    })
    return ()=>{cancel?.();cancelFallback?.();detach?.()}
  }, [name, lines])
  const paint = result?.lines === lines ? result.rows : undefined
  const ids=useMemo(()=>name && interactive ? sourceTargets(name,lines,symbols) : undefined,[name,lines,interactive,symbols])
  return useMemo(() => name ? lines.map((line,i) => renderLine(line,paint?.[i],ids?.get(i+1))) : [],
    [name,lines,paint,ids])
}
