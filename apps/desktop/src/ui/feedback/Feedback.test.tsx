import {afterEach,expect,test,vi} from 'vitest'
import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {Feedback,type Problem} from './Feedback'
afterEach(cleanup)
const cases:[Problem,RegExp,boolean][]=[
  ['EMPTY',/没有匹配/,false],['PARTIAL',/部分结果/,false],['TIMEOUT',/超时/,true],
  ['BAD_CURSOR',/分页已过期/,true],['INDEX_NOT_READY',/索引/,true],['FORBIDDEN',/授权/,false],
  ['UNAUTHORIZED',/授权/,false],['UNAVAILABLE',/不可用/,true],['NO_RELEASE',/指定发布/,true],
]
test.each(cases)('%s has explicit recovery semantics',(code,label,retryable)=>{
  const retry=vi.fn()
  render(<Feedback code={code} retry={retry}/>)
  expect(screen.getByRole(code==='EMPTY' || code==='PARTIAL' ? 'status' : 'alert').textContent).toMatch(label)
  expect(retry).not.toHaveBeenCalled()
  if (retryable) {
    fireEvent.click(screen.getByRole('button',code==='BAD_CURSOR'?{name:'重新读取第一页'}:{}))
    expect(retry).toHaveBeenCalledOnce()
  } else expect(screen.queryByRole('button')).toBeNull()
})

test.each(['BAD_SOURCE','BAD_PACKAGE','BAD_QUERY','DUPLICATE_REQUEST','DUPLICATE_RELEASE',
  'STALE_PARENT','REPLAY_MISMATCH','INTERNAL'] as const)('%s shows a status without internal codes',code=>{
  render(<Feedback code={code}/>)
  expect(screen.getByRole('alert').textContent).toMatch(/^[\u4e00-\u9fff]+。$/)
})
