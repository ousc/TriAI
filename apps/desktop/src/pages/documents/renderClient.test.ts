import {afterEach,expect,test,vi} from 'vitest'
import {renderDocument} from './renderClient'

afterEach(()=>vi.unstubAllGlobals())

test('returning to Markdown bypasses pending source highlighting, without stale callbacks',async()=>{
  const submit=vi.fn()
  let finish!:(html?:string)=>void
  class RecordingWorker {
    onmessage!:(e:unknown)=>void
    postMessage({id,body}:{id:number;body:string}){
      submit(body)
      finish=html=>this.onmessage({data:{id,html}})
    }
  }
  vi.stubGlobal('Worker',RecordingWorker)
  const canceled=vi.fn(),visible=vi.fn()
  renderDocument('chapter',canceled)?.()
  renderDocument('chapter',visible)
  await Promise.resolve()
  finish('<p>result</p>')
  expect(submit).toHaveBeenCalledTimes(1)
  expect(canceled).not.toHaveBeenCalled()
  expect(visible).toHaveBeenCalledWith('<p>result</p>')
  renderDocument('long source',vi.fn())
  const returned=vi.fn()
  renderDocument('chapter',returned)
  expect(returned).toHaveBeenCalledWith('<p>result</p>')
  expect(submit).toHaveBeenCalledTimes(2)
  finish()
  renderDocument('long source',vi.fn())
  expect(submit).toHaveBeenCalledTimes(3)
  finish('x'.repeat(4*1024*1024))
  renderDocument('long source',vi.fn())
  expect(submit).toHaveBeenCalledTimes(4)
  finish('ok')
  renderDocument('chapter edited',vi.fn())
  expect(submit).toHaveBeenCalledTimes(5)
})
