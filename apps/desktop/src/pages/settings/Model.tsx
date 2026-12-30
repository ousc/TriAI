import {useState} from 'react'
import {Cpu} from 'lucide-react'
import {Input} from '../../components/ui/Fields'
import {Button} from '../../components/ui/Button'
import {localModel,saveModel} from '../assistant/model'

import {Providers} from '../assistant/Providers'
import {saveApis,useApiProviders} from '../assistant/provider-state'

export function Model(){
 const apis=useApiProviders()
 const [error,setError]=useState('')
 return <div><Providers providers={apis} setProviders={change=>{
  try{saveApis(change);setError('')}catch{setError('模型提供商未保存')}
 }}/>
 {error&&<div role="alert">{error}</div>}
 {localModel()&&<details className="mt-6"><summary className="cursor-pointer text-sm">本机对话模型</summary><Local/></details>}
 </div>
}
function Local(){
  const [initial]=useState(localModel)
  const [port,setPort]=useState(String(initial?.port??11434))
  const [name,setName]=useState(initial?.model??'')
  const [message,setMessage]=useState('')
  return <section className="aux-card">
    <h2><Cpu aria-hidden/>本机对话模型</h2>
    <label>端口<Input type="number" min={1} max={65535} value={port}
      onChange={e=>{setPort(e.target.value);setMessage('')}}/></label>
    <label>模型名<Input value={name} placeholder="模型名称" spellCheck={false}
      onChange={e=>{setName(e.target.value);setMessage('')}}/></label>
    <div className="preferences-row">
      <span>对话与工具结果发送至<small>http://127.0.0.1:{port||'…'}/v1/chat/completions</small></span>
      <Button onClick={()=>{
        try{saveModel(Number(port),name);setMessage('已保存')}
        catch(error){setMessage(error instanceof Error?error.message:'保存失败')}
      }}>保存</Button>
    </div>
    <span role="status">{message}</span>
  </section>
}
