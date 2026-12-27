import {act,cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {BrandScene} from './index'

afterEach(()=>{
  cleanup()
  document.documentElement.removeAttribute('data-reduce-motion')
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

test('static frames skip motion observers and background controls',()=>{
  const observe=vi.fn()
  const media=vi.fn()
  vi.stubGlobal('matchMedia',media)
  vi.stubGlobal('IntersectionObserver',class {observe=observe;disconnect(){} })
  const {container}=render(<BrandScene variant="sync" controls staticFrame/>)
  expect(container.querySelector('.tri-thread')).toBeTruthy()
  expect(container.querySelector('button')).toBeNull()
  expect(observe).not.toHaveBeenCalled()
  expect(media).not.toHaveBeenCalled()
})

test('system and app motion preferences independently suppress motion and controls',async()=>{
  vi.spyOn(document,'hasFocus').mockReturnValue(true)
  vi.spyOn(document,'hidden','get').mockReturnValue(false)
  vi.stubGlobal('IntersectionObserver',undefined)
  const media=Object.assign(new EventTarget(),{matches:true})
  vi.stubGlobal('matchMedia',()=>media)
  const {container}=render(<BrandScene variant="honey" controls/>)
  const motion=()=>container.firstElementChild?.getAttribute('data-motion')
  expect(motion()).toBe('static')
  expect(screen.queryByRole('button')).toBeNull()
  await act(async()=>{document.documentElement.toggleAttribute('data-reduce-motion',true)})
  act(()=>{media.matches=false;media.dispatchEvent(new Event('change'))})
  expect(motion()).toBe('static')
  await act(async()=>{document.documentElement.removeAttribute('data-reduce-motion')})
  expect(motion()).toBe('running')
  fireEvent.click(screen.getByRole('button',{name:'暂停品牌动画'}))
  act(()=>{media.matches=true;media.dispatchEvent(new Event('change'))})
  expect(motion()).toBe('static')
  expect(screen.queryByRole('button')).toBeNull()
  act(()=>{media.matches=false;media.dispatchEvent(new Event('change'))})
  expect(motion()).toBe('paused')
  expect(screen.getByRole('button',{name:'播放品牌动画'})).toBeTruthy()
})

test('a hidden page cannot resume on focus or a stale visibility notification',()=>{
  vi.spyOn(document,'hasFocus').mockReturnValue(true)
  vi.spyOn(document,'hidden','get').mockReturnValue(false)
  const callbacks:Array<(entries:{isIntersecting:boolean}[])=>void>=[]
  vi.stubGlobal('IntersectionObserver',class {
    constructor(cb:typeof callbacks[number]){callbacks.push(cb)}
    observe(){}
    disconnect(){}
  })
  const view=render(<BrandScene variant="sync"/>)
  const motion=()=>view.container.firstElementChild?.getAttribute('data-motion')
  act(()=>callbacks[0]([{isIntersecting:true}]))
  expect(motion()).toBe('running')
  fireEvent(window,new Event('pagehide'))
  fireEvent(window,new Event('focus'))
  expect(motion()).toBe('paused')
  fireEvent(window,new Event('pageshow'))
  expect(motion()).toBe('running')
  view.rerender(<BrandScene variant="sync" paused/>)
  view.rerender(<BrandScene variant="sync"/>)
  act(()=>callbacks[0]([{isIntersecting:true}]))
  expect(motion()).toBe('paused')
  act(()=>callbacks[1]([{isIntersecting:true},{isIntersecting:false}]))
  expect(motion()).toBe('paused')
  act(()=>callbacks[1]([{isIntersecting:true}]))
  expect(motion()).toBe('running')
})

test('the engraving settles once per document and only replays on request',()=>{
  vi.spyOn(document,'hasFocus').mockReturnValue(true)
  vi.spyOn(document,'hidden','get').mockReturnValue(false)
  vi.stubGlobal('IntersectionObserver',undefined)
  const first=render(<BrandScene/>)
  const scene=first.container.firstElementChild!
  expect(scene.getAttribute('data-motion')).toBe('running')
  const end=()=>Object.assign(new Event('animationend',{bubbles:true}),{animationName:'tri-intro'})
  fireEvent(scene.querySelector('.tri-glint')!,end())
  expect(scene.getAttribute('data-motion')).toBe('running')
  fireEvent(screen.getByRole('img'),end())
  expect(scene.getAttribute('data-motion')).toBe('static')
  first.unmount()
  const again=render(<BrandScene/>)
  expect(again.container.firstElementChild?.getAttribute('data-motion')).toBe('static')
  fireEvent.click(screen.getByRole('button',{name:'播放品牌动画'}))
  expect(again.container.firstElementChild?.getAttribute('data-motion')).toBe('running')
})

test('welcome uses the local engraving without an unstoppable animation inside the image',()=>{
  const {container}=render(<BrandScene staticFrame/>)
  const scene=screen.getByRole('img',{name:/三位宁芙/})
  const src=scene.querySelector('img')!.getAttribute('src')!
  expect(src.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true)
  const still=decodeURIComponent(src.slice(src.indexOf(',')+1))
  expect(still).toContain('<g id="thriai">')
  expect(still).not.toMatch(/@keyframes|animation[-:]|<animate|(?:href|src)="(?!#)/)
  expect(container.querySelector('.tri-scene')?.getAttribute('data-motion')).toBe('static')
  expect(scene.querySelector('.tri-wheel')).toBeTruthy()
  expect(scene.querySelector('.tri-thread')).toBeTruthy()
  expect(screen.queryByRole('button')).toBeNull()
})

test('local illustrations are independent, decorative by default and omit the large engraving',()=>{
  const {container}=render(<>
    <BrandScene variant="mark"/><BrandScene variant="honey"/>
    <BrandScene variant="sync" label="同步分支"/><BrandScene variant="honey"/>
  </>)
  expect(screen.getAllByRole('img')).toEqual([screen.getByRole('img',{name:'同步分支'})])
  expect(container.querySelector('img')).toBeNull()
  const used=new Set<string>()
  const scenes=Array.from(container.querySelectorAll('.tri-scene-art'))
  expect(scenes).toHaveLength(4)
  for(const svg of scenes){
    const ids=Array.from(svg.querySelectorAll('[id]'),node=>node.id)
    for(const id of ids){
      expect(used.has(id)).toBe(false)
      used.add(id)
    }
    for(const match of svg.innerHTML.matchAll(/(?:url\(#|href="#)([\w-]+)/g))expect(ids).toContain(match[1])
  }
})

test('visibility, focus and scrolling cannot override manual pause',()=>{
  vi.spyOn(document,'hasFocus').mockReturnValue(true)
  const hidden=vi.spyOn(document,'hidden','get').mockReturnValue(false)
  let notify!:(visible:boolean)=>void
  const disconnect=vi.fn()
  vi.stubGlobal('IntersectionObserver',class {
    constructor(cb:(entries:{isIntersecting:boolean}[])=>void){
      notify=isIntersecting=>cb([{isIntersecting}])
    }
    observe(){}
    disconnect=disconnect
  })
  const {container,unmount}=render(<BrandScene variant="honey" controls/>)
  const motion=()=>container.firstElementChild?.getAttribute('data-motion')
  expect(motion()).toBe('paused')
  act(()=>notify(true))
  expect(motion()).toBe('running')
  fireEvent(window,new Event('blur'))
  expect(motion()).toBe('paused')
  fireEvent(window,new Event('focus'))
  expect(motion()).toBe('running')
  hidden.mockReturnValue(true)
  fireEvent(document,new Event('visibilitychange'))
  expect(motion()).toBe('paused')
  act(()=>notify(false))
  hidden.mockReturnValue(false)
  fireEvent(document,new Event('visibilitychange'))
  expect(motion()).toBe('paused')
  act(()=>notify(true))
  fireEvent.click(screen.getByRole('button',{name:'暂停品牌动画'}))
  fireEvent(window,new Event('focus'))
  expect(motion()).toBe('paused')
  fireEvent.click(screen.getByRole('button',{name:'播放品牌动画'}))
  act(()=>notify(true))
  expect(motion()).toBe('running')
  unmount()
  expect(disconnect).toHaveBeenCalled()
})
