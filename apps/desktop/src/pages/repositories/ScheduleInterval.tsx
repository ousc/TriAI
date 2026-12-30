import React from 'react'
import WheelPicker, {type WheelColumn} from '../../components/kokonutui/wheel-picker'
import {Button} from '../../preview/ui/button'

const units = [
  ['days','天',366,86400],
  ['hours','时',24,3600],
  ['minutes','分',60,60],
  ['seconds','秒',60,1],
] as const
const columns: WheelColumn[] = units.map(([id,label,count])=>({
  id,label,loop:id!=='days',className:'min-w-0 flex-1',
  options:Array.from({length:count},(_,i)=>({
    value:String(i), label:id==='days'?String(i):String(i).padStart(2,'0'),
  })),
}))
const presets = [60,300,900,3600,86400]
export function duration(seconds:number){
  return units.map(([,unit,count,scale])=>{
    const n=Math.floor(seconds/scale)%count
    return n?n+(unit==='时'?'小时':unit==='分'?'分钟':unit):''
  }).join('')||'0秒'
}
export const times = presets.map(n=>'每 '+duration(n))
export function intervalOf(value:string|number){
  return typeof value==='number'?value:presets[times.indexOf(value)]
}
export function supported(n:number){return Number.isInteger(n)&&n>=1&&n<=31536000}
export function next(value:string|number){return Date.now()+intervalOf(value)*1000}
export function nextLabel(t:number){
  const d=new Date(t)
  const day=d.toDateString()===new Date().toDateString()?'今天':d.toLocaleDateString('zh-CN')
  return day+' '+d.toLocaleTimeString('zh-CN',{hour12:false})
}

export function ScheduleInterval({seconds,change,paused}:{
  seconds:number;change:(n:number)=>void;paused:boolean
}){
 const [revision,reset]=React.useState(0)
 const value=Object.fromEntries(units.map(([key,,count,scale])=>[key,String(Math.floor(seconds/scale)%count)]))
 return <div className="grid min-w-0 gap-2">
   <div className="flex items-center justify-between gap-2 flex-wrap">
     <strong>同步间隔 · {duration(seconds)}</strong>
     {supported(seconds)?<small>{paused?'计划已暂停':'保存后首次执行 · '+nextLabel(next(seconds))}</small>:<span role="alert" className="text-rose-300">请选择 1 秒至 365 天</span>}
   </div>
   <div className="grid grid-cols-4 px-3 text-center text-xs text-muted-foreground" aria-hidden="true">
     {columns.map(c=><span key={c.id}>{c.label}</span>)}
   </div>
   <WheelPicker key={revision} columns={columns} label="同步间隔" value={value}
     onValueChange={values=>change(units.reduce((total,[key,,,scale])=>total+Number(values[key])*scale,0))}/>
   <div role="group" aria-label="常用间隔" className="flex flex-wrap gap-1.5">
     {presets.map(n=><Button key={n} size="sm" variant={seconds===n?'secondary':'ghost'} aria-pressed={seconds===n}
       onClick={()=>{reset(i=>i+1);change(n)}}>{duration(n)}</Button>)}
   </div>
 </div>
}
