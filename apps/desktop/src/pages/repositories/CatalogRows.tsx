import {cloneElement,useLayoutEffect,useRef,type ReactElement} from 'react'
import {useVirtualizer} from '@tanstack/react-virtual'

type Props<T> = {
  rows: T[]
  layout: 'cards' | 'table'
  filter: string
  children: (row:T,index:number)=>ReactElement
}

export function CatalogRows<T>({rows,layout,filter,children}:Props<T>){
  const viewport=useRef<HTMLDivElement>(null)
  const table=layout==='table'
  const windowed=useVirtualizer({
    enabled:table,
    count:rows.length,
    getScrollElement:()=>viewport.current,
    estimateSize:()=>44,
    overscan:6,
  })
  useLayoutEffect(()=>{
    const node=viewport.current
    if(!table||!node)return
    const resize=()=>{
      const bottom=node.closest('main')?.getBoundingClientRect().bottom??window.innerHeight
      node.style.height=Math.max(88,Math.min(bottom,window.innerHeight)-node.getBoundingClientRect().top-20)+'px'
    }
    const observer=new ResizeObserver(resize)
    for(const sibling of node.parentElement?.children??[])if(sibling!==node)observer.observe(sibling)
    observer.observe(document.documentElement)
    window.addEventListener('resize',resize)
    resize()
    return ()=>{observer.disconnect();window.removeEventListener('resize',resize)}
  },[table])
  useLayoutEffect(()=>{if(viewport.current)viewport.current.scrollTop=0},[filter,layout])
  const items=windowed.getVirtualItems()
  return <div ref={viewport} data-view={layout} role="list" aria-label="仓库列表"
    style={table?{overflow:'auto',overflowAnchor:'none',overscrollBehavior:'contain'}:undefined}>
    {table?<div style={{height:windowed.getTotalSize(),position:'relative'}}>
      {items.map(({index,start})=>cloneElement(children(rows[index],index) as ReactElement<Record<string,unknown>>,{
        ref:windowed.measureElement,'data-index':index,'aria-posinset':index+1,'aria-setsize':rows.length,
        style:{position:'absolute',left:0,top:0,width:'100%',transform:'translateY('+start+'px)',contentVisibility:'visible'}
      }))}
    </div>:rows.map(children)}
  </div>
}
