import { useLayoutEffect, useRef, useState, type UIEvent } from 'react'

// Large collections retain the caller's stable row keys. Spacer heights
// approximate the off-screen content; visible rows keep their natural height
// so that wrapped paths, zoomed text and expanded children are never clipped.
export function useRowWindow<T>(rows:readonly T[],estimate:number,filter='') {
  const viewport=useRef<HTMLDivElement>(null)
  const [position,setPosition]=useState({filter,start:0})
  const requested=useRef<{index:number;selector:string}|undefined>(undefined)
  const anchor=useRef<{index:number;top:number}|'end'|undefined>(undefined)
  const limit=32
  const dense=rows.length>limit
  const last=Math.max(0,rows.length-limit)
  const start=dense && filter===position.filter ? Math.min(position.start,last) : 0
  const end=Math.min(rows.length,start+limit)
  function scroll(event:UIEvent<HTMLDivElement>) {
    const root=event.currentTarget
    const {scrollTop,scrollHeight,clientHeight}=root
    if (!dense) return
    const atEnd=clientHeight>0 && scrollTop+clientHeight>=scrollHeight-1
    let index=atEnd ? last : Math.min(last,Math.max(0,Math.floor(scrollTop/estimate)-6))
    // Use measured rows for continuous scrolling. Only a jump across a
    // spacer needs an estimated index. Ignore child call lists here.
    anchor.current=atEnd?'end':undefined
    if (!atEnd && clientHeight>0 && scrollTop>0) {
      const top=root.getBoundingClientRect().top
      for (const node of root.querySelectorAll<HTMLElement>('[data-read-row]')) {
        if (node.closest('[data-reading-window]')!==root) continue
        const box=node.getBoundingClientRect()
        if (box.bottom<=top || box.top>=top+clientHeight) continue
        const visible=Number(node.dataset.readRow)
        index=Math.min(last,Math.max(0,visible-6))
        anchor.current={index:visible,top:box.top-top}
        break
      }
    }
    if (index!==start) setPosition({filter,start:index})
    else anchor.current=undefined
  }
  function focus(index:number,selector:string) {
    if (index<0 || index>=rows.length) return
    anchor.current=undefined
    requested.current={index,selector}
    const offset=Math.max(0,Math.min(index-6,last))
    if (viewport.current && (index<start || index>=end)) viewport.current.scrollTop=offset*estimate
    setPosition({filter,start:index<start||index>=end?offset:start})
  }
  useLayoutEffect(()=>{
    if (position.filter!==filter) {
      if (viewport.current) viewport.current.scrollTop=0
      setPosition({filter,start:0})
      requested.current=undefined
      anchor.current=undefined
    }
    const restore=anchor.current
    anchor.current=undefined
    const root=viewport.current
    if (root && restore==='end') root.scrollTop=root.scrollHeight
    else if (root && typeof restore==='object') {
      const row=[...root.querySelectorAll<HTMLElement>('[data-read-row="'+restore.index+'"]')]
        .find(node=>node.closest('[data-reading-window]')===root)
      if (row) root.scrollTop+=row.getBoundingClientRect().top-root.getBoundingClientRect().top-restore.top
    }
    const pending=requested.current
    if (pending && viewport.current) {
      const node=[...viewport.current.querySelectorAll<HTMLElement>('[data-read-index="'+pending.index+'"]'+pending.selector)]
        .find(node=>node.closest('[data-reading-window]')===viewport.current)
      requested.current=undefined
      node?.focus({preventScroll:true})
      node?.scrollIntoView?.({block:'nearest',inline:'nearest'})
    }
  },[position,filter])
  return {rows:rows.slice(start,end),start,focus,
    frame:{ref:viewport,'data-reading-window':'',onScroll:scroll,style:dense ? {
      overflow:'auto',maxHeight:'min(60vh, 32rem)',overflowAnchor:'none' as const,
    } : undefined},
    spacer:{paddingTop:start*estimate,paddingBottom:(rows.length-end)*estimate},
  }
}
