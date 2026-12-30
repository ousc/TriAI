import {afterEach,expect,it,vi} from 'vitest'
import {act,cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {BrowserNavigation,useSessionTab} from './useSessionTab'
import {currentRoute,routeTo,sourceLocation} from './browserRoute'
import {useSourcePanels} from '../pages/documents/SourcePanels'
import {PullReferences} from '../browser-dev/PullReferences'

afterEach(()=>{
  cleanup()
  history.replaceState(null,'','/')
  vi.unstubAllGlobals()
})
function Shell(){
  const [page,select]=useSessionTab<string>('page','repositories',['repositories','pulls','settings'])
  const [tab,change]=useSessionTab<string>('settings','2',['2'])
  return <div><output>{page}:{tab}</output><button onClick={()=>select('settings')}>settings</button>
    <button onClick={()=>change('2')}>appearance</button></div>
}
it('restores exact PR, file and line, clears nested fields on page changes and restricts member tabs',async()=>{
  const file='源 码/a+#?.h'
  routeTo({page:'pulls',repo:'a/b',pr:42,pulls:'github',file})
  render(<BrowserNavigation.Provider value><Shell/></BrowserNavigation.Provider>)
  expect(screen.getByText('pulls:2')).toBeTruthy()
  act(()=>routeTo({page:'repositories',repo:'repo',branch:'fix/1',commit:'c'.repeat(40),file,line:7,end:11}))
  expect(sourceLocation(currentRoute())).toEqual({path:file,line:7,endLine:11})
  const before=history.length
  act(()=>routeTo({file}))
  expect(history.length).toBe(before)
  fireEvent.click(screen.getByText('settings'))
  expect(location.hash).toBe('#/settings')
  act(()=>history.back())
  await waitFor(()=>expect(screen.getByText('repositories:2')).toBeTruthy())
  expect(currentRoute().get('file')).toBe(file)
  act(()=>history.back())
  await waitFor(()=>expect(screen.getByText('pulls:2')).toBeTruthy())
  expect(currentRoute().get('pr')).toBe('42')
  act(()=>history.forward())
  await waitFor(()=>expect(screen.getByText('repositories:2')).toBeTruthy())
  act(()=>routeTo({page:'settings',settings:'5'}))
  expect(screen.getByText('settings:2')).toBeTruthy()
  expect(sourceLocation(new URLSearchParams({file:'../file'}))).toBeUndefined()
})
it('opens the phone file drawer, closes via backdrop and reopens',()=>{
  vi.stubGlobal('innerWidth',390)
  function Drawer(){
    const panels=useSourcePanels(undefined,'a.cpp')
    return <div {...panels.attributes}>{panels.toggle('left')}{panels.backdrop}<div className="file-view"><div className="pages"/></div></div>
  }
  const {container}=render(<Drawer/>)
  const root=container.firstElementChild as HTMLElement
  expect(root.dataset.sourceMode).toBe('drawer')
  for(let i=0;i<2;i++){
    fireEvent.click(screen.getByLabelText('展开文件树'))
    expect(root.dataset.filesHidden).toBe('false')
    fireEvent.click(container.querySelector('.source-backdrop')!)
    expect(root.dataset.filesHidden).toBe('true')
  }
})
it('queries an exact PR target, never substitutes its revision for a missing fork',async()=>{
  const commit='a'.repeat(40)
  const requests:object[]=[]
  vi.stubGlobal('fetch',async (url:string,init:RequestInit)=>{
    const result=url==='/__triai/local'?[{url:'https://github.com/a/lib.git',name:'lib',branches:[{name:'main',commit}]}]:{pending:false,total:0,items:[]}
    if(url==='/__triai/evidence')requests.push(JSON.parse(String(init.body)))
    return {ok:true,json:async()=>({result})}
  })
  render(<PullReferences provider="github" review={{targetRepo:'a/lib',targetRef:'main',base:commit,target:commit,headRepo:'b/lib',headRef:'main',head:commit}}
    file={{path:'new.h',previous:'old.h',status:'renamed',patch:''}}/>)
  await screen.findByText('此文件暂无关联记录')
  expect(requests).toEqual([expect.objectContaining({op:'discover',repo:'lib',commit,path:'old.h'})])
  expect(screen.getByText(/提交分支.*尚未收录/)).toBeTruthy()
  fireEvent.click(screen.getByRole('button',{name:/查看源码/}))
  expect(currentRoute().get('file')).toBe('old.h')
})
