import { selectChoice } from '@/components/ui/selectChoice'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, test } from 'vitest'
import { App } from '../../App'
import { navigate, parseRoute } from '../../navigation/routes'
import { sampleHost } from '../overview/sampleHost'
import { SymbolReader, symbolKey, type Declaration, type ReadKnowledge } from './SymbolReader'

afterEach(() => {cleanup();history.replaceState(null,'','/')})
const context = {workspace:'fixture',release:'r1'}
const symbol:Declaration = {
  target:'a',module:'io',declaration:'123456789012345678901',signature:'receive()',honey:'h1',location:'receiver:71',
  references:[
    {id:'1',kind:'bound',declaration:'77',location:'a:7',honey:'h2'},
    {id:'2',kind:'ambiguous',candidates:['23','24'],location:'b:7',honey:'h3'},
    {id:'3',kind:'unbound',location:'c:7',honey:'h4'},
  ],
  fragments:[],
}
const other = {...symbol,target:'b',location:'receiver:100'}
const read:ReadKnowledge = async scope => ({...scope,coverage:'complete',declarations:[symbol,other]})

test('same name and declaration across two targets requires explicit choice', async () => {
  const host = {...sampleHost(),knowledge:read}
  navigate({page:'knowledge',context,selection:symbol.declaration})
  render(<App workspaceHost={host} resolve={async () => context}/>)
  await screen.findByText('请按目标选择声明')
  expect(screen.getByRole('group',{name:'声明列表'})).toBeTruthy()
  expect(screen.getAllByText('receive()')).toHaveLength(2)
  selectChoice(screen.getByLabelText('构建目标'),'b')
  fireEvent.click(screen.getByText('receive()'))
  expect(screen.getByText('b · receiver:100')).toBeTruthy()
  expect(screen.getByText('已绑定 · 77')).toBeTruthy()
  expect(screen.getByText('歧义 · 候选 23、24')).toBeTruthy()
  expect(screen.getByText('未绑定')).toBeTruthy()
  fireEvent.click(screen.getByText('查看调用'))
  expect(parseRoute(location.hash)).toEqual({page:'calls',context,selection:symbolKey(other)})
})

test('the same fragment carries version-specific scope and review evidence', async () => {
  const readDocs: ReadKnowledge = async scope => ({
    ...scope,coverage:'complete',declarations:[{...symbol,fragments:[{
      document:'spec.md',revision:'D1',fragment:'4',section:'事件',anchor:'evt',bytes:['8','14'],text:'事件',
      applicability:scope.release === 'r1' ? 'applies' : 'outside',recheck:scope.release === 'r2',
      supersedes:'D0',supersededBy:'D2',reviewItem:'item7',
      relations:[{kind:'concept',label:'路由',decision:'candidate'}],
    }]}],
  })
  const one = render(<SymbolReader read={readDocs} context={context} selection={symbolKey(symbol)}/>)
  await screen.findByText('适用')
  expect(screen.getByText('事件 · #evt · 字节 [8, 14)')).toBeTruthy()
  expect(screen.getByText('路由 · 候选')).toBeTruthy()
  expect(screen.getByText('取代 D0')).toBeTruthy()
  expect(screen.getByText('已被 D2 取代')).toBeTruthy()
  const changed = {...context,release:'r2'}
  one.rerender(<SymbolReader read={readDocs} context={changed} selection={symbolKey(symbol)}/>)
  await screen.findByText('不适用')
  expect(screen.getByText(/待复核/)).toBeTruthy()
  expect(screen.queryByText(/已实现|已过期/)).toBeNull()
  fireEvent.click(screen.getByText('复核片段'))
  expect(parseRoute(location.hash)).toEqual({page:'review',context:changed,selection:'item7'})
})
