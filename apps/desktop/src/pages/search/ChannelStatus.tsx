import {Button as UiButton} from '../../components/ui/Button'
import {Disclosure} from '../../components/ui/Disclosure'
import { RefreshCw } from 'lucide-react'
import type { Release } from '../../api/contracts'

export type TextIndex = Release & { generation:string; tokenizer:string; chunker:string }
export type VectorIndex = TextIndex & { model:string; dimensions:number; distance:string }
export type Channels = { text:TextIndex|null; vector:VectorIndex|null }
export const labels = {exact:'精确',text:'词法',vector:'语义'} as const

// Ignore a stale descriptor even if a provider reports the channel as ready.
export function pinnedChannels(scope:Release, channels:Channels):Channels {
  function valid(index:TextIndex|null) {
    return index && index.workspace === scope.workspace && index.release === scope.release &&
      index.generation.trim() && index.tokenizer.trim() && index.chunker.trim()
  }
  const {text,vector} = channels
  return {
    text: valid(text) ? text : null,
    vector: vector && valid(vector) && vector.model.trim() && vector.distance.trim() &&
      Number.isSafeInteger(vector.dimensions) && vector.dimensions > 0 ? vector : null,
  }
}

// Cursor continuation is bound to immutable descriptors, not object key order.
export function fingerprint({text,vector}:Channels) {
  return JSON.stringify([text?.generation,text?.tokenizer,text?.chunker,
    vector?.generation,vector?.tokenizer,vector?.chunker,vector?.model,vector?.dimensions,vector?.distance])
}

export function ChannelStatus({channels,onlyExact,retry,busy}:{
  channels:Channels; onlyExact:boolean; retry:()=>void; busy:boolean
}) {
  return <div className="lookup-status" role="group" aria-label="检索通道">
    <span>精确 · 可用</span>
    {!onlyExact && <>
      {(['text','vector'] as const).map(key => {
        const index = channels[key]
        return index ? <Disclosure key={key} title={index.generation} label={<>{labels[key]} · {index.generation.length>20?index.generation.slice(0,12)+'…':index.generation}</>}>
          {index.generation.length>20&&<div>索引版本 <code>{index.generation}</code></div>}
          分词 {index.tokenizer} · 分段 {index.chunker}
          {key === 'vector' && channels.vector && <div>
            模型 {channels.vector.model} · {channels.vector.dimensions} 维 · {channels.vector.distance}
          </div>}
        </Disclosure> : <span key={key} className="lookup-warning">{labels[key]} · 未就绪</span>
      })}
      {(!channels.text || !channels.vector) &&
        <UiButton disabled={busy} onClick={retry}><RefreshCw aria-hidden="true"/>重试索引</UiButton>}
    </>}
  </div>
}
