import {act,renderHook} from '@testing-library/react'
import {expect,test,vi} from 'vitest'
import {useCode} from './Code'
import {renderDocument} from './renderClient'
vi.mock('./renderClient',()=>({renderDocument:vi.fn()}))

test('deferred highlighting resumes when a source selection clears',()=>{
 const pre=document.createElement('pre')
 pre.className='rawdoc'
 pre.textContent='return'
 document.body.append(pre)
 const selection=window.getSelection()!
 selection.selectAllChildren(pre)
 const lines=['return']
 const hook=renderHook(()=>useCode('source.cpp',lines))
 act(()=>vi.mocked(renderDocument).mock.calls[0][1]('<pre class="codehl"><code><span class="codehl-line"><span class="codehl-token" style="color:#AF00DB;">return</span></span></code></pre>'))
 expect(hook.result.current[0]).toBe('return')
 act(()=>{selection.removeAllRanges();document.dispatchEvent(new Event('selectionchange'))})
 expect(hook.result.current[0]).toMatchObject([{props:{style:{color:'rgb(175, 0, 219)'}}}])
 hook.unmount()
 pre.remove()
})
