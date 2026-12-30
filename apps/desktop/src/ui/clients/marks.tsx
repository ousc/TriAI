import codex from './codex.svg?inline'
import claude from './claudecode.svg?inline'
export function CodexMark({size=21}:{size?:number}){
  return <img src={codex} width={size} height={size} alt="" aria-hidden/>
}
export function ClaudeMark({size=21}:{size?:number}){
  return <img src={claude} width={size} height={size} alt="" aria-hidden/>
}
