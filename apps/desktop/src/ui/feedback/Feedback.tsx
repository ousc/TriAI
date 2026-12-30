import {Button as UiButton} from '../../components/ui/Button'
import type { ErrorCode } from '../../api/contracts'
import {useId} from 'react'
import { Notice } from '../Controls'
import './empty.css'

export type Problem = ErrorCode | 'EMPTY' | 'PARTIAL'
export function describe(code:Problem):{text:string;action?:string} {
  switch (code) {
    case 'EMPTY': return {text:'没有匹配项'}
    case 'PARTIAL': return {text:'仅显示部分结果'}
    case 'INDEX_NOT_READY': return {text:'索引未就绪。',action:'重新检查索引'}
    case 'INVALID_BASE': return {text:'仓库或依赖绑定无效。'}
    case 'UNAUTHORIZED':
    case 'FORBIDDEN': return {text:'当前授权无法访问此内容。'}
    case 'NO_RELEASE': return {text:'指定发布不可用。',action:'重试'}
    case 'BAD_CURSOR': return {text:'分页已过期。',action:'重新读取第一页'}
    case 'TIMEOUT': return {text:'请求超时。',action:'重试'}
    case 'BUSY': return {text:'本机服务繁忙。',action:'重试'}
    case 'UNAVAILABLE': return {text:'本机服务不可用。',action:'重试'}
    case 'CANCELLED': return {text:'读取已取消。',action:'继续读取'}
    case 'BAD_FRAME':
    case 'BAD_PROTOCOL': return {text:'服务响应与当前请求不匹配。'}
    case 'DUPLICATE_REQUEST': return {text:'请求重复。'}
    case 'BAD_QUERY': return {text:'查询条件无效。'}
    case 'BAD_PACKAGE': return {text:'发布包无效。'}
    case 'BAD_SOURCE': return {text:'原文不可用。'}
    case 'STALE_PARENT': return {text:'基础版本已变更。'}
    case 'DUPLICATE_RELEASE': return {text:'发布已存在。'}
    case 'REPLAY_MISMATCH': return {text:'回放结果不一致。'}
    default: return {text:'读取失败。'}
  }
}

export function Feedback({code,retry}:{code:Problem;retry?:()=>void}) {
  const description=useId()
  const message = describe(code)
  const info = code==='PARTIAL'||code==='EMPTY'||code==='CANCELLED'
  return <>
    {code==='EMPTY'&&<span className="feedback-stars" aria-hidden="true"/>}
    <Notice id={description} tone={info?'info':'error'}>{message.text}</Notice>
    {message.action && retry && <UiButton aria-describedby={description} onClick={retry}>{message.action}</UiButton>}
  </>
}
