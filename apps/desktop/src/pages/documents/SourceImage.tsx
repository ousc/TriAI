import { useState, useLayoutEffect, useRef } from 'react'
import {remember,type Reading} from './sourceSession'
import { Maximize, ZoomIn } from 'lucide-react'
import { Button } from '../../components/ui/Button'

export function SourceImage({ path, image, resume, scope }: { path: string; image: string; resume?: Reading; scope?: string }) {
  const [original, setOriginal] = useState(!!resume?.raw)
  const view = useRef<HTMLDivElement>(null)
  const initial = useRef(resume)
  const [dimensions, setDimensions] = useState('')
  const [failed, setFailed] = useState(false)
  function save(container:HTMLDivElement){
    if (scope && dimensions) remember(scope,'reading',{path,raw:original,left:container.scrollLeft,top:container.scrollTop})
  }
  useLayoutEffect(()=>{
    const container=view.current
    if (!container || !dimensions) return
    if (initial.current && original) {
      container.scrollLeft=initial.current.left
      container.scrollTop=initial.current.top
    }
    initial.current=undefined
    save(container)
  },[original,dimensions])
  if (failed) return <div role="status">无法解码图片</div>
  return (
    <>
      <div className="docbar">
        <span className="grow">{dimensions}</span>
        <Button type="button" onClick={() => setOriginal(!original)}>
          {original ? <Maximize /> : <ZoomIn />}
          {original ? '适应窗口' : '原始大小'}
        </Button>
      </div>
      <div ref={view} onScroll={e=>save(e.currentTarget)} className="pages source-image" data-original={original || undefined}>
        <img
          alt={path}
          src={image}
          decoding="async"
          onError={() => setFailed(true)}
          onLoad={({ currentTarget: img }) => setDimensions(img.naturalWidth + ' × ' + img.naturalHeight)}
        />
      </div>
    </>
  )
}
