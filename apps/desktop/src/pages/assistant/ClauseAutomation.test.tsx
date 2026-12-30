// @vitest-environment jsdom
import {act,cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {ClauseAutomation,ClausePreference} from './ClauseAutomation'
import {reviewClauses} from './clauseReview'
import {choose,setTrust,turnSettings} from './provider-state'

vi.mock('./clauseReview',()=>({reviewClauses:vi.fn()}))
const catalog=vi.hoisted(()=>({agents:[{id:'codex',name:'Codex',current:'A',ids:{A:'id-a',B:'id-b'},reasoning:{}}]}))
vi.mock('./modelCatalog',()=>({agents:()=>catalog.agents,useCatalog:()=>catalog}))
const view=<><ClauseAutomation/><ClausePreference/></>
afterEach(()=>{
  cleanup()
  localStorage.clear()
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.resetAllMocks()
})
test('browser never offers native document authorization',()=>{
  render(view)
  expect(screen.queryByRole('switch')).toBeNull()
})
test('only an explicit grant can transmit a snippet, bound to the chosen read-only model',async()=>{
  vi.useFakeTimers()
  const input='a'.repeat(64)
  const invoke=vi.fn(async(_command:string,args:Record<string,unknown>)=>args.op==='pending'?[{input}]:args.op==='begin'?'attempt-a':null)
  vi.stubGlobal('__TAURI_INTERNALS__',{invoke})
  choose({provider:'codex',model:'B',effort:''})
  setTrust('完全信任')
  vi.mocked(reviewClauses).mockImplementation(async(_provider,_tasks,signal)=>{
    expect(turnSettings(signal)).toMatchObject({modelId:'id-b',readOnly:true,full:false})
    return {[input]:null}
  })
  render(view)
  const wait=(ms:number)=>act(async()=>{await vi.advanceTimersByTimeAsync(ms)})
  await wait(30_000)
  expect(invoke).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole('switch',{name:'自动核对条款'}))
  await wait(5)
  const identity={provider:'codex',model:'id-b'}
  expect(invoke.mock.calls).toEqual([
    ['triai_clauses',{op:'configure_joint',...identity,budget:10}],
    ['triai_clauses',{op:'pending',...identity,limit:6}],
    ['triai_clauses',{op:'begin',...identity,ids:[input]}],
    ['triai_clauses',{op:'save',...identity,attempt:'attempt-a',answers:{[input]:null}}],
  ])
  act(()=>choose({provider:'codex',model:'A',effort:''}))
  await wait(15_000)
  expect(invoke).toHaveBeenLastCalledWith('triai_clauses',{op:'configure',provider:null,model:'',budget:0})
  expect(invoke).toHaveBeenCalledTimes(5)
  expect(reviewClauses).toHaveBeenCalledTimes(1)
  expect(screen.getByRole('switch').getAttribute('aria-checked')).toBe('false')
})
