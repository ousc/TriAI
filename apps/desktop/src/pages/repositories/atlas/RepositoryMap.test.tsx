import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import {afterEach,beforeEach,expect,test,vi} from 'vitest'
import {loadAtlasData,type AtlasLink,type AtlasSnapshot} from '@/api/atlasData'
import {filterLinks,mapPins,matchingPin,searchPaths} from './atlasModel'
import {MapView} from './RepositoryMap'
import {RepositoryCatalog} from '../PublishedCatalog'
import {RepoAtlas} from '../RepoAtlas'
import {BrowserCatalog} from '@/browser-dev/Catalog'

vi.mock('@/api/atlasData',()=>({loadAtlasData:vi.fn(),readAtlasFile:vi.fn()}))
vi.mock('./atlasCanvas.mjs',()=>({mountAtlas:()=>({dispose(){},filter(){},edges(){},dismiss(){}})}))
const a='1'.repeat(40),b='2'.repeat(40)
const edge:AtlasLink={source:'guide',sourceCommit:a,from:'chapters/user.md',line:8,text:'可通过窗口关闭服务',
  target:'widget',targetCommit:b,to:'src/close.cpp',endLine:21,targetText:'void Close() {}',
  status:'verified',kind:'doccode',resource:'对应实现',count:1}
const data:AtlasSnapshot={release:'test',repositories:[{repo:'guide',commit:a,files:[edge.from]},
  {repo:'widget',commit:b,files:[edge.to]}],warnings:[],links:[edge,{...edge,status:'candidate',targetCommit:a}]}
const rows=data.repositories.map(({repo,commit})=>({id:repo,branch:'main',commit,name:repo}))
beforeEach(()=>{
  vi.mocked(loadAtlasData).mockResolvedValue(data)
  vi.spyOn(HTMLCanvasElement.prototype,'getContext').mockReturnValue({} as CanvasRenderingContext2D)
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('matchMedia',()=>({matches:false,addEventListener(){},removeEventListener(){}}))
})
afterEach(()=>{cleanup();vi.unstubAllGlobals();vi.restoreAllMocks();vi.clearAllMocks()})

test('path search, version, status and endpoint identity stay independent',()=>{
  expect(searchPaths(data,'widget/src/close')).toEqual([{repo:'widget',path:edge.to}])
  expect(searchPaths(data,'chapters')).toEqual([{repo:'guide',path:'chapters/'}])
  expect(filterLinks(data,'doccode',false,'current','窗口')).toEqual([edge])
  expect(filterLinks(data,'',true,'current','')).toEqual([])
  expect(filterLinks(data,'',true,'older','')).toEqual([data.links[1]])
  const dest={repo:'widget',commit:b,path:edge.to,line:21}
  expect(matchingPin(rows,dest)).toBe(rows[1])
  expect(matchingPin([...rows,{...rows[1],branch:'next'}],dest)).toBeUndefined()
  expect(matchingPin(rows,{...dest,commit:a})).toBeUndefined()
})
test('map uses the shared citation and opens the exact two endpoint commits and lines',async()=>{
  const open=vi.fn(()=>true)
  render(<MapView snapshot={data} readFile={vi.fn()} onOpen={open}/>)
  expect(screen.queryByLabelText('关系类型')).toBeNull()
  fireEvent.click(screen.getByRole('button',{name:'切换视图'}))
  fireEvent.click(screen.getByRole('button',{name:'guide'}))
  fireEvent.click(screen.getAllByLabelText('close.cpp:21')[0])
  fireEvent.click(screen.getByText(/widget \/ src\/close.cpp/))
  expect(open).toHaveBeenCalledWith(expect.objectContaining({repo:'widget',commit:b,path:edge.to,line:21}))
  fireEvent.click(screen.getAllByText(/guide \/ chapters\/user.md/)[0])
  expect(open).toHaveBeenCalledWith(expect.objectContaining({repo:'guide',commit:a,path:edge.from,line:8}))
  expect(screen.queryByLabelText('核验状态')).toBeNull()
})
test('desktop passes only the visible pins, cancelling previous and unmounted reads',async()=>{
  const view=render(<RepositoryCatalog items={rows} release="r"/>)
  fireEvent.click(screen.getByText('关系图'))
  await screen.findByLabelText('适配地图')
  const options=vi.mocked(loadAtlasData).mock.calls[0][0]!
  expect(options.release).toBe('r')
  expect(options.pins).toHaveLength(2)
  fireEvent.change(screen.getByLabelText('搜索仓库'),{target:{value:'guide'}})
  await waitFor(()=>expect(loadAtlasData).toHaveBeenCalledTimes(2))
  expect(options.signal?.aborted).toBe(true)
  const last=vi.mocked(loadAtlasData).mock.calls[1][0]!
  expect(last.pins).toEqual([{name:'guide',branch:'main',commit:a}])
  view.unmount()
  expect(last.signal?.aborted).toBe(true)
})
test('browser catalog resolves the actual tracked branch before querying the same map',async()=>{
  vi.stubGlobal('fetch',async()=>({ok:true,json:async()=>({result:[{name:'widget',branches:[{name:'main',commit:a},{name:'dev',commit:b}]}]})}))
  render(<BrowserCatalog view="repositories" rows={[{name:'widget',url:null,branches:['dev']}]} onAdd={()=>{}} save={()=>true}/>)
  fireEvent.click(screen.getByText('关系图'))
  await screen.findByLabelText('适配地图')
  expect(vi.mocked(loadAtlasData).mock.calls[0][0]?.pins).toEqual([{name:'widget',branch:'dev',commit:b}])
})

test('multiple branches share a map node but preserve the selected source binding',()=>{
  const next={...rows[1],branch:'next'}
  const pins=[...rows,next]
  expect(mapPins(pins,new Map(),'next').selected).toEqual([rows[0],next])
  expect(mapPins(pins,new Map([['widget','next']]),'').selected).toEqual([rows[0],next])
  expect(matchingPin(pins,{repo:'widget',commit:b,branch:'next',path:edge.to,line:21})).toBe(next)
})

test('candidate-only snapshots expose unconfirmed records with a distinct status',()=>{
  render(<MapView snapshot={{...data,links:[data.links[1]]}} readFile={vi.fn()} onOpen={()=>false}/>)
  fireEvent.click(screen.getByRole('button',{name:'切换视图'}))
  fireEvent.click(screen.getByRole('button',{name:'guide'}))
  expect(screen.getByText(/待核对/)).toBeTruthy()
})

test('group layout uses remote ownership, hides repositories reversibly and shares zoom controls',()=>{
  const repositories=data.repositories.map(r=>({...r,web:'https://host.test/team/'+r.repo}))
  const {container}=render(<MapView snapshot={{...data,repositories,warnings:['冻结快照'],pending:true}} readFile={vi.fn()} onOpen={()=>false}/>)
  const click=(name:string)=>fireEvent.click(screen.getByRole('button',{name}))
  expect(screen.queryByText(/仓库地图 ·|冻结快照|正在更新关联/)).toBeNull()
  expect(container.querySelectorAll('.repo-map-actions button')).toHaveLength(2)
  click('切换视图')
  expect(screen.getByRole('heading',{name:'team · 2'})).toBeTruthy()
  click('隐藏 guide')
  expect(screen.queryByRole('button',{name:'guide'})).toBeNull()
  expect((screen.getByRole('button',{name:'隐藏 widget'}) as HTMLButtonElement).disabled).toBe(true)
  click('显示全部')
  expect(screen.getByRole('button',{name:'guide'})).toBeTruthy()
  click('放大')
  expect(screen.getByText('125%')).toBeTruthy()
  click('适配地图')
  expect(screen.getByText('100%')).toBeTruthy()
  click('全屏')
  click('退出全屏')
  click('切换视图')
  expect(screen.queryByRole('region',{name:'按组织分组'})).toBeNull()
})

test('large organizations continue across spare columns without duplicating repositories',()=>{
  const repositories=Array.from({length:56},(_,i)=>({
    repo:'repo_'+i,web:'https://host.test/'+(i<43?'engine':'language')+'/repo_'+i,commit:a,files:[],
  }))
  const {container}=render(<MapView snapshot={{...data,repositories,links:[]}} readFile={vi.fn()} onOpen={()=>false}/>)
  fireEvent.click(screen.getByRole('button',{name:'切换视图'}))
  const columns=Array.from(container.querySelectorAll('.organization-column'))
  expect(columns.map(col=>col.querySelectorAll('.organization-repo').length)).toEqual([15,14,14,13])
  const titles=Array.from(container.querySelectorAll('.organization-repo button[aria-pressed]'),button=>button.textContent)
  expect(new Set(titles)).toEqual(new Set(repositories.map(r=>r.repo)))
  expect(screen.getByText('language · 13')).toBeTruthy()
})

test('a read-only map opens a single repository and restores the same selection without live access',()=>{
  const {container}=render(<MapView snapshot={data} readFile={vi.fn()} onOpen={()=>false}/>)
  const click=(name:string)=>fireEvent.click(screen.getByRole('button',{name}))
  click('切换视图')
  click('guide')
  click('系统架构')
  expect(screen.getByLabelText('切换架构仓库').textContent).toContain('guide')
  expect(container.querySelector<HTMLElement>('.repo-map')?.style.display).toBe('none')
  click('仓库地图')
  expect(screen.getByRole('complementary',{name:'关联来源'}).textContent).toContain('guide')
  expect(loadAtlasData).not.toHaveBeenCalled()
})
test('live architecture reads only the selected repository when opened and opens a member in the code tab',async()=>{
  const pin={name:'guide',branch:'main',commit:a,workspace:'work',repository:'anchor'}
  render(<RepoAtlas pin={pin} branches={['main']} back={vi.fn()} files={['chapters/user.md']}><div>source</div></RepoAtlas>)
  expect(loadAtlasData).not.toHaveBeenCalled()
  fireEvent.mouseDown(screen.getByRole('tab',{name:'系统架构'}),{button:0})
  await waitFor(()=>expect(loadAtlasData).toHaveBeenCalledTimes(1))
  const opts=vi.mocked(loadAtlasData).mock.calls[0][0]!
  expect(opts.pins).toEqual([pin])
  expect(opts.architecture).toEqual({repo:pin.name,commit:pin.commit})
  const visit=vi.fn()
  const hasScroll='scrollIntoView' in HTMLElement.prototype
  window.addEventListener('triai:atlas-visit',visit)
  try{
    vi.stubGlobal('requestAnimationFrame',(fn:FrameRequestCallback)=>setTimeout(()=>fn(0),0))
    if(!HTMLElement.prototype.scrollIntoView)Object.defineProperty(HTMLElement.prototype,'scrollIntoView',{value:vi.fn(),configurable:true})
    await waitFor(()=>expect(screen.queryByText('正在读取仓库结构…')).toBeNull())
    const group=screen.getByLabelText('组件分布').querySelector('button[aria-label="chapters"]')!
    fireEvent.click(group)
    const members=await screen.findByText('1 个成员文件')
    fireEvent.click(members)
    fireEvent.click(within(members.closest('details')!).getByTitle('chapters/user.md'))
    await waitFor(()=>expect(visit).toHaveBeenCalledTimes(1))
    expect(visit.mock.calls[0][0].detail).toMatchObject({path:'chapters/user.md',line:1})
    expect(screen.getByRole('tab',{name:'代码'}).getAttribute('aria-selected')).toBe('true')
    expect(opts.signal?.aborted).toBe(true)
  }finally{
    window.removeEventListener('triai:atlas-visit',visit)
    if(!hasScroll)Reflect.deleteProperty(HTMLElement.prototype,'scrollIntoView')
  }
})

test('the live map requests one authorized repository when opening architecture',async()=>{
  const pin={name:'guide',branch:'main',commit:a}
  render(<MapView snapshot={data} readFile={vi.fn()} onOpen={()=>false} livePins={[pin,{name:'widget',branch:'main',commit:b}]}/>)
  for(const name of ['切换视图','guide','系统架构'])fireEvent.click(screen.getByRole('button',{name}))
  await waitFor(()=>expect(loadAtlasData).toHaveBeenCalledTimes(1))
  expect(vi.mocked(loadAtlasData).mock.calls[0][0]).toMatchObject({pins:[pin],architecture:{repo:pin.name,commit:pin.commit}})
  await waitFor(()=>expect(screen.queryByText('正在读取仓库结构…')).toBeNull())
})
