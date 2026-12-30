// @vitest-environment node
import {expect,it} from 'vitest'
import {recoverCpp} from './recoverCpp'
import {parseSymbols} from './parseSymbols'

it('recovers braced C++ defaults without moving declaration and call spans', async()=>{
  const body='// 参数\r\nvoid run(const Config& opt = {}, Flags f = {false, true}) { dispatch(); }'
  const view=recoverCpp('a.hpp',body)
  expect(Buffer.byteLength(view)).toBe(Buffer.byteLength(body))
  const tree=await parseSymbols('a.hpp',view,true)
  expect(tree?.partial).toBe(false)
  expect(tree?.rows?.[0]?.calls).toContainEqual(expect.objectContaining({
    symbol:'dispatch',line:2,column:body.split('\n')[1].indexOf('dispatch')+1,
  }))
})

it('leaves calls, variables, macros, text and non-C++ sources intact',()=>{
  const body=`#define F(T) void run(T x = {})
// void run(Config x = {})
auto s = R"(void run(Config x = {}))";
Config a = {};
void run(Config b = {make()}, Config c = {a});`
  expect(recoverCpp('a.cpp',body)).toBe(body)
  expect(recoverCpp('a.c','void run(Config x = {});')).toBe('void run(Config x = {});')
})
