import {afterEach,expect,test} from 'vitest'
import {readCatalog,writeCatalog} from './storage'

afterEach(()=>localStorage.clear())
const row={name:'example',url:'https://example.org/team/example.git',branches:['main']}
test('saved branches survive a reload and removing the last entry clears only the browser catalog',()=>{
  localStorage.setItem('other','keep')
  writeCatalog([row,{...row,branches:['dev']}])
  expect(readCatalog()).toEqual([{...row,branches:['main','dev']}])
  writeCatalog([])
  expect(readCatalog()).toEqual([])
  expect(localStorage.getItem('other')).toBe('keep')
})
test('invalid addresses cannot silently replace the saved catalog',()=>{
  writeCatalog([row])
  expect(()=>writeCatalog([{...row,url:'https://user:password@example.org/team/example.git'}])).toThrow()
  expect(readCatalog()).toEqual([row])
})
