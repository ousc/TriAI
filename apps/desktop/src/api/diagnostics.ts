import { errors } from './generated'
import { ServiceError } from './contracts'

// Deliberately no message, stack, route, filesystem or request-payload fields.
type Issue = Readonly<{request:string; category:string}>
const history:Issue[] = []
let next = 0n
export function diagnose(error:unknown):Issue {
  const category = error instanceof ServiceError && (error.code==='UNAVAILABLE' || errors.some(code=>code===error.code))
    ? error.code : error instanceof TypeError ? 'TYPE_ERROR' : 'RENDER_ERROR'
  const issue = Object.freeze({request:'D'+String(++next).padStart(6,'0'),category})
  history.push(issue)
  if (history.length>32) history.shift()
  return issue
}
export function exportDiagnostics() {
  return JSON.stringify(history.map(({request,category})=>({request,category})))
}
