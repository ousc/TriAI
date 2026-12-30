import {cleanup,fireEvent,render,screen} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import type {AtlasLink} from '../../api/atlasData'
import {parse} from './library'
import {attachInlineSources,sourceIndex} from './inlineSources'
import {InlineCitations} from './InlineCitations'

afterEach(cleanup)
const pin={name:'guide',commit:'a'.repeat(40)}
const file={name:'manual.md',digest:'digest',md:'# Title\n使用方法\n:::en\nUsage\n:::'}
const link:AtlasLink={
  source:pin.name,sourceCommit:pin.commit,from:file.name,line:2,text:'使用方法',
  target:'lib',targetCommit:'b'.repeat(40),to:'src/usage.cc',endLine:4,targetText:'void usage() {}',
  count:1,kind:'doccode',resource:'对应实现',status:'verified',
}

test('binds both endpoints, retaining distinct kinds and rejecting stale versions and mismatched excerpts',()=>{
  const rows=sourceIndex(pin,file,[link,link,{...link,sourceCommit:pin.commit.slice(0,8)},
    {...link,source:'other'},{...link,text:'不同内容'},{...link,line:0},
    {...link,kind:'interface',status:'candidate'}],[])
  expect(rows.size).toBe(1)
  expect(rows.get(2)?.map(row=>[row.kind,row.candidate])).toEqual([['对应实现',false],['接口',true]])
  const reverse=sourceIndex({name:link.target,commit:link.targetCommit},
    {name:link.to,md:'\n\n\n'+link.targetText,digest:'x'},[link],[])
  expect(reverse.get(4)?.[0]).toMatchObject({incoming:true,there:{path:file.name,line:2,commit:pin.commit}})
})

test('places translated sources on the visible paragraph without moving their original line',()=>{
  const doc=parse(file,'en')
  const dom=document.createElement('div')
  dom.innerHTML='<h1>Title</h1><p>Usage</p>'
  const rows=sourceIndex(pin,file,[link],[])
  attachInlineSources(dom,doc.projected,rows,doc.translations)
  expect(dom.querySelector('p triai-source')?.getAttribute('line')).toBe('2')
})

test('does not guess which paragraph survived an ambiguous render',()=>{
  const dom=document.createElement('div')
  dom.innerHTML='<p>使用方法</p>'
  const rows=sourceIndex(pin,file,[link],[])
  expect(attachInlineSources(dom,['使用方法','使用方法'],rows).size).toBe(0)
})

test('separates pending evidence, expands the actual excerpt and opens the exact repository revision',()=>{
  const cross=vi.fn(()=>true)
  const items=sourceIndex(pin,file,[{...link,status:'candidate'}],[]).get(2)!
  render(<InlineCitations items={items} jump={{load:vi.fn(),open:vi.fn(),cross}}/>)
  expect(screen.queryByText('usage.cc:4')).toBeNull()
  fireEvent.click(screen.getByText('1 处待核对'))
  fireEvent.click(screen.getByText('usage.cc:4'))
  expect(screen.getByText(link.targetText)).toBeTruthy()
  fireEvent.click(screen.getByText('查看原文'))
  expect(cross).toHaveBeenCalledWith({repo:link.target,path:link.to,commit:link.targetCommit,line:4,endLine:4})
})
