import {Loading} from '../../components/ui/Loading'
import {InlineCitations,type Jump} from './InlineCitations'
import {attachInlineSources,type Citation} from './inlineSources'
import {renderDocument} from './renderClient'
import { useEffect, useState, useLayoutEffect, useMemo, useRef } from 'react'
import {cleanCode} from './Code'
import parseHtml, { Element, Text, type DOMNode } from 'html-react-parser'
import { DocumentCitation } from '../../components/kokonutui/ai-citations'
import type { parse, Fragment } from './library'
type Doc = ReturnType<typeof parse>
function text(n: DOMNode): string {
  return n instanceof Text
    ? n.data
    : n instanceof Element && n.attribs.class !== 'link-error'
      ? n.children.map((c) => text(c as DOMNode)).join('')
      : ''
}
function unique(list: Fragment[]) {
  return list.length === 1 ? list[0] : undefined
}
export function documentPath(base:string, relative:string) {
  if (!relative || /^(?:\/|[a-z][\w+.-]*:)|[\\\x00-\x1f]/i.test(relative)) return
  const parts=base.split('/').slice(0,-1)
  for (const segment of relative.split('/')) {
    if (!segment || segment==='.') continue
    if (segment==='..') {
      if (!parts.length) return
      parts.pop()
    } else parts.push(segment)
  }
  return parts.join('/')
}
export function resolve(href: string, label: string, doc: Doc, all: Doc[]) {
  let link = href
  try {
    link = decodeURIComponent(href)
  } catch {
    return
  }
  const m = link.match(/^\*(\d+)\*#~/)
  const [path, hash] = link.split('#')
  const name = path.replace(/^\.\//, '').replace(/\.html$/i, '.md')
  const dir = (p: string) => p.slice(0, p.lastIndexOf('/') + 1)
  const base = dir(doc.name)
  const relative = documentPath(doc.name,name)
  const docs = m
    ? all.filter((y) => y.num === m[1] && dir(y.name) === base)
    : !path || path === '~'
      ? [doc]
      : all.filter(
          (y) =>
            y.name === relative ||
            (hash?.match(/^L\d+-[a-f0-9]{64}$/) && y.name === name && hash.endsWith('-' + y.digest)),
        )
  if (docs.length !== 1) return
  const d = docs[0]
  if (!hash && path !== '~') return d.parts[0]
  const anchor = hash?.match(/^L(\d+)(?:-([a-f0-9]{64}))?$/)
  if (anchor) {
    if (anchor[2] && anchor[2] !== d.digest) return
    return unique(d.parts.filter((x) => x.line === Number(anchor[1])))
  }
  const target = (m || hash === '~' || path === '~' ? label : hash).toLowerCase()
  return unique(
    d.parts.filter((x) =>
      [x.title.toLowerCase(), x.title.toLowerCase().replace(/\s+/g, '-')].includes(target),
    ),
  )
}
export function Body({
  sources, navigation, line,
  paths, onOpenDocument,
  restore,
  onReferences,
  body,
  all,
  doc,
  jump,
  section,
}: {
  sources?: ReadonlyMap<number,Citation[]>
  navigation?: Jump
  line?: number
  paths?: readonly string[]
  onOpenDocument?: (path:string,hash:string)=>void
  restore?: () => boolean
  onReferences?: (value:{doc:Doc;targets:Fragment[]})=>void
  section?: string
  body: string
  all: Doc[]
  doc: Doc
  jump: (id: string) => void
}) {
  const root = useRef<HTMLDivElement>(null)
  const [result, set] = useState<{ body: string; html?: string }>()
  useEffect(() => renderDocument(body,html=>set({body,html})),[body])
  const html=result?.body===body ? result.html : undefined
  const {safe,anchors}=useMemo(()=>{
    if(html===undefined)return {safe:'',anchors:undefined}
    const container = document.createElement('div')
    container.append(cleanCode(html))
    // Only internally inserted markers survive: the sanitizer rejects custom elements.
    const anchors=sources?.size?attachInlineSources(container,doc.projected,sources,doc.translations):undefined
    return {safe:container.innerHTML,anchors}
  },[html,doc,sources])
  const located=line!==undefined&&anchors?.has(line)
  // Keep a single MarkIt document so references, notes and tables retain
  // their surrounding context even after following an inline citation.
  useLayoutEffect(() => {
    if (!section || !root.current || result?.body !== body) return
    const part = doc.parts.find((p) => p.id === section)
    if (!part || restore?.()) return
    if(line){
      const target=root.current.querySelector<HTMLElement>('[data-evidence-line="'+line+'"]')
      if(target){target.scrollIntoView({block:'center'});return}
    }
    if (part === doc.parts[0]) {
      root.current.closest('.pages')?.scrollTo(0, 0)
      return
    }
    const headings = Array.from(root.current.querySelectorAll<HTMLElement>('h1,h2,h3,h4,h5,h6'))
    const parts = doc.parts.filter((p) => /^#{1,6}\s+/.test(p.body))
    const clean = (s: string) =>
      s
        .replace(/[*_~`]/g, '')
        .replace(/\s+/g, ' ')
        .trim()
    const matches = headings.filter((h) => clean(h.innerText) === clean(part.title))
    const index = parts.indexOf(part)
    const target =
      matches.length === 1
        ? matches[0]
        : index >= 0 && parts.length === headings.length
          ? headings[index]
          : undefined
    target?.scrollIntoView({ block: 'start' })
  }, [section, result, body, doc.name, line, located])
  // Share only the unambiguous links resolved by this very MarkIt render.
  const references = new Map<string, Fragment>()
  useEffect(() => {
    if (onReferences && result?.body === body)
      onReferences({doc,targets:[...references.values()]})
  },[onReferences,result,body,doc,all])
  if (result?.body !== body) return <Loading title="排版中…"/>
  if (result.html === undefined) return <div role="alert">无法预览这份文档，请切换到原文</div>
  return (
    <div className="markdown" ref={root}>
      {parseHtml(safe, {
        replace(n) {
          if (!(n instanceof Element)) return
          if(n.name==='triai-source'){
            const line=Number(n.attribs.line)
            const items=anchors?.get(line)
            return items&&navigation?<span data-evidence-line={line}>
              {doc.translations.has(line)&&<small>另一语言的来源</small>}
              <InlineCitations items={items} jump={navigation}/>
            </span>:<></>
          }
          const cls = n.attribs.class
          if (!cls?.startsWith('codehl-')) delete n.attribs.class
          if (cls === 'link-error') return <></>
          if (n.name !== 'a') return
          const label = text(n).trim()
          const x = resolve(n.attribs.href || '', label, doc, all)
          if (!x && paths && onOpenDocument) {
            try {
              const [path,hash=''] = (n.attribs.href || '').split('#',2)
              const target=documentPath(doc.name,decodeURIComponent(path).replace(/\.html$/i,'.md'))
              const anchor=decodeURIComponent(hash)
              if (target && /\.(md|markdown)$/i.test(target) && paths.includes(target))
                return <button className="doc-relative" type="button" onClick={()=>onOpenDocument(target,anchor)}>{label}</button>
            } catch { /* Malformed URL remains plain text. */ }
          }
          if (!x)
            return (
              <span>
                {label}
                {/#L\d+-[a-f0-9]{64}$/.test(n.attribs.href || '') && <small> · 待复核</small>}
              </span>
            )
          references.set(x.id,x)
          return (
            <span className="mdCite">
              {label}{' '}
              <DocumentCitation
                source={{ title: x.title, location: (x.num || x.name) + ' · L' + x.line, excerpt: x.snippet }}
                onOpen={() => jump(x.id)}
              />
            </span>
          )
        },
      })}
    </div>
  )
}
