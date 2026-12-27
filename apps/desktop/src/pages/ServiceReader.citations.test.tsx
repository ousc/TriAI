import {act,cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {DesktopApp} from '../App'
import type {Frame} from '../api/contracts'
import type {NativeBridge,NativeEvent} from '../api/native'
import {navigate,parseRoute} from '../navigation/routes'

afterEach(()=>{
  cleanup()
  vi.unstubAllGlobals()
  history.replaceState(null,'','/')
})

const pin={workspace:'sample',release:'p1'}
const handle='a'.repeat(64)
const rule_version='triai/1'
function openCalls(){
  const requests:Frame[]=[]
  const listeners=new Set<(event:NativeEvent)=>void>()
  const bridge:NativeBridge={
    protocol:1,workspace:pin.workspace,generation:'grant',
    subscribe(listener){ listeners.add(listener); return ()=>listeners.delete(listener) },
    cancel:async()=>{},
    async send(frame){
      requests.push(frame)
      const {id,op}=frame
      if(op==='context')return {id,result:{...pin,rule_version,targets:['7'],snapshots:['1'],changes:[]}}
      if(op==='calls')return {id,result:{...pin,next_cursor:null,coverage:'complete',
        items:[{caller:'13',site:'91',callee:'24',honey_id:handle}]}}
      if(op==='explain')return {id,result:{...pin,rule_version,result:{
        view:'summary',honey_id:handle,member:true,relation:'R18',args:['7','91','24'],
      }}}
      throw Error('unexpected read')
    },
  }
  vi.stubGlobal('triAI',bridge)
  navigate({page:'calls',selection:'13',context:pin})
  render(<DesktopApp/>)
  return {requests,revoke:()=>act(()=>listeners.forEach(listener=>listener('revoked')))}
}

test('citation preview is local and the click opens the pinned summary',async()=>{
  const {requests}=openCalls()
  const button=await screen.findByRole('button',{name:'查看蜜 '+handle})
  expect(button.textContent).toBe('查看蜜')
  const count=requests.length
  act(()=>button.focus())
  const preview=screen.getByRole('tooltip')
  expect(preview.id).toBe(button.getAttribute('aria-details'))
  expect(preview.textContent).toContain('13 → 24 · 调用点 91')
  expect(preview.textContent).toContain('工作区 sample · 发布 p1')
  expect(preview.textContent).toContain(handle)
  expect(preview.querySelector('a')).toBeNull()
  expect(requests).toHaveLength(count)
  fireEvent.keyDown(button,{key:'Escape'})
  expect(screen.queryByRole('tooltip')).toBeNull()
  expect(document.activeElement).toBe(button)
  fireEvent.click(button)
  await screen.findByText('R18(7, 91, 24)')
  expect(parseRoute(location.hash)).toEqual({page:'honey',context:pin,selection:handle})
  expect(requests.at(-1)?.args).toEqual({...pin,view:'summary',subject:{honey_id:handle}})
})

test('revoking the grant removes an open preview without another read',async()=>{
  const {requests,revoke}=openCalls()
  const button=await screen.findByRole('button',{name:'查看蜜 '+handle})
  act(()=>button.focus())
  expect(screen.getByRole('tooltip')).toBeTruthy()
  const count=requests.length
  revoke()
  expect(screen.queryByRole('tooltip')).toBeNull()
  expect(document.body.textContent).not.toContain(handle)
  expect(button.isConnected).toBe(false)
  expect(requests).toHaveLength(count)
})

test('hover previews a citation without navigating and closes on release switch',async()=>{
  const {requests}=openCalls()
  const button=await screen.findByRole('button',{name:'查看蜜 '+handle})
  const count=requests.length
  const pointer=Object.assign(new Event('pointerover',{bubbles:true}),{pointerType:'mouse'})
  fireEvent(button,pointer)
  await screen.findByRole('tooltip')
  expect(requests).toHaveLength(count)
  expect(parseRoute(location.hash)?.page).toBe('calls')
  act(()=>navigate({page:'calls',context:{...pin,release:'p2'},selection:'13'}))
  expect(screen.queryByRole('tooltip')).toBeNull()
  expect(button.isConnected).toBe(false)
})
