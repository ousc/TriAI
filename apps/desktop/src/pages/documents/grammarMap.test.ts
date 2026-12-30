// @vitest-environment node
import {describe,expect,it} from 'vitest'
import {grammarFor,grammarNames} from './grammarMap'
import {treeBodies} from './treeBodies'
import {parseSymbols} from './parseSymbols'

const c='int atlasProbe(int inputValue) { return targetFn(inputValue); } // ignoredFn()'
const js='function atlasProbe(inputValue) { return targetFn(inputValue); } // ignoredFn()'
const ts='function atlasProbe(inputValue: number): number { return targetFn(inputValue); } // ignoredFn()'
const managed='class Worker { int atlasProbe(int inputValue) { return targetFn(inputValue); } } // ignoredFn()'
const programs:[string,string,string][]=[
  ['bash','demo.sh','atlasProbe() { targetFn "$1"; } # ignoredFn'],
  ['c','demo.c',c],
  ['c_sharp','demo.cs',managed],
  ['cpp','demo.cpp',c],
  ['dart','demo.dart',c],
  ['elisp','demo.el','(defun atlasProbe (inputValue) (targetFn inputValue)) ;; ignoredFn'],
  ['elixir','demo.ex','defmodule Worker do\n  def atlasProbe(inputValue), do: targetFn(inputValue) # ignoredFn()\nend'],
  ['elm','Demo.elm','module Demo exposing (..)\n\natlasProbe inputValue =\n    targetFn inputValue\n-- ignoredFn'],
  ['go','demo.go','package demo\nfunc atlasProbe(inputValue int) int { return targetFn(inputValue) } // ignoredFn()\n'],
  ['java','Worker.java',managed],
  ['javascript','demo.js',js],
  ['kotlin','demo.kt','fun atlasProbe(inputValue: Int): Int { return targetFn(inputValue) } // ignoredFn()\n'],
  ['lua','demo.lua','function atlasProbe(inputValue) return targetFn(inputValue) end -- ignoredFn()'],
  ['objc','demo.m',c],
  ['ocaml','demo.ml','let atlasProbe inputValue = targetFn inputValue (* ignoredFn *)'],
  ['php','demo.php','<?php function atlasProbe($inputValue) { return targetFn($inputValue); } // ignoredFn()\n'],
  ['python','demo.py','def atlasProbe(inputValue):\n    return targetFn(inputValue) # ignoredFn()\n'],
  ['ql','Demo.ql','predicate atlasProbe(int inputValue) { targetFn(inputValue) } // ignoredFn()\n'],
  ['rescript','Demo.res','let atlasProbe = (inputValue) => targetFn(inputValue) // ignoredFn()\n'],
  ['ruby','demo.rb','def atlasProbe(inputValue)\n  targetFn(inputValue) # ignoredFn()\nend\n'],
  ['rust','demo.rs','fn atlasProbe(inputValue: i32) -> i32 { targetFn(inputValue) } // ignoredFn()'],
  ['scala','Demo.scala','object Worker { def atlasProbe(inputValue: Int): Int = targetFn(inputValue) } // ignoredFn()'],
  ['solidity','Demo.sol','contract Worker { function atlasProbe(uint inputValue) public returns (uint) { return targetFn(inputValue); } } // ignoredFn()'],
  ['swift','Demo.swift','func atlasProbe(_ inputValue: Int) -> Int { return targetFn(inputValue) } // ignoredFn()\n'],
  ['tlaplus','Demo.tla','---- MODULE Demo ----\natlasProbe(inputValue) == targetFn(inputValue)\n\\* ignoredFn()\n====\n'],
  ['tsx','demo.tsx',ts],
  ['typescript','demo.ts',ts],
  ['zig','demo.zig','fn atlasProbe(inputValue: i32) i32 { return targetFn(inputValue); } // ignoredFn()\n'],
]

const documents:[string,string,string][]=[
  ['css','demo.css','/* ignoredFn() */ .item { color: red; }'],
  ['embedded_template','demo.erb','<p><%= name %></p>'],
  ['html','demo.html','<!-- ignoredFn() --><p>demo</p>'],
  ['json','demo.json','{"value":"ignoredFn()"}'],
  ['systemrdl','demo.rdl','addrmap demo { reg { field {} value[7:0]; } data; }; // ignoredFn()'],
  ['toml','demo.toml','name = "demo" # ignoredFn()\n'],
  ['vue','Demo.vue','<template><div>demo</div></template>'],
  ['yaml','demo.yml','name: demo # ignoredFn()\n'],
]

describe('packaged Tree-sitter grammars',()=>{
  it('names every packaged grammar once',()=>{
    expect([...programs,...documents].map(([name])=>name).sort()).toEqual([...grammarNames].sort())
    expect(new Set(grammarNames).size).toBe(36)
  })
  it.each(programs)('%s loads, resolves declaration and call positions, excludes comments',async(grammar,path,body)=>{
    expect(grammarFor(path)).toBe(grammar)
    const parsed=await parseSymbols(path,body)
    expect(parsed?.grammar).toBe(grammar)
    const position=(name:string,kind:'declaration'|'call')=>{
      const before=body.slice(0,body.indexOf(name)).split('\n')
      return expect.objectContaining({name,kind,line:before.length,column:before.at(-1)!.length+1})
    }
    expect(parsed?.items).toContainEqual(position('atlasProbe','declaration'))
    expect(parsed?.items).toContainEqual(position('targetFn','call'))
    expect(parsed?.items.filter(item=>item.name==='ignoredFn'||item.name==='inputValue'&&item.kind!=='occurrence')).toEqual([])
  },30_000)
  it.each(programs)('%s assigns calls only to the executable body',async(_,name,md)=>{
    const rows=await treeBodies({name,md,digest:''})
    const probe=rows?.find(row=>row.head.name==='atlasProbe')
    expect(probe?.calls.map(call=>call.symbol)).toEqual(['targetFn'])
    const site=probe!.calls[0]
    expect(md.split('\n')[site.line-1].slice(site.column-1)).toMatch(/^targetFn/)
  },30_000)
  it.each(documents)('%s loads and does not invent function calls',async(grammar,path,body)=>{
    expect(grammarFor(path)).toBe(grammar)
    const parsed=await parseSymbols(path,body)
    expect(parsed?.grammar).toBe(grammar)
    expect(parsed?.items.filter(item=>item.name==='ignoredFn'&&item.kind==='call')).toEqual([])
  },30_000)
  it.each([['.bashrc','bash'],['Cargo.lock','toml'],['src/Main.ets','typescript'],['Demo.C','cpp'],
    ['.emacs','elisp'],['Gemfile','ruby'],['src/demo.unknown',undefined],['src/Spec.cj',undefined]])(
    'maps %s', (path,grammar)=>expect(grammarFor(path!)).toBe(grammar))
})

it('recovers C++ headers, conditional declarations and final directives without moving anchors',async()=>{
  const body=['namespace demo {','#ifdef FAST','MRT_EXPORT int first();','#else','MRT_EXPORT void other();','#endif','}', '#include "local.h"'].join('\r\n')
  const parsed=await parseSymbols('api.h',body)
  expect(parsed?.partial).toBe(false)
  for(const name of ['first','other']){
    const item=parsed?.items.find(row=>row.name===name)
    expect(item).toBeDefined()
    expect(body.split('\n')[item!.line-1].slice(item!.column-1)).toMatch(new RegExp('^'+name))
  }
  expect((await parseSymbols('broken.cpp','int broken( {'))?.partial).toBe(true)
})

it('keeps nested functions, closures, defaults and overload signatures out of the enclosing call set',async()=>{
  const md='function outer(x = initial()){function inner(){nested()} register(()=>delayed()); direct(x)}'
  const rows=await treeBodies({name:'test.js',md,digest:''})
  expect(rows?.map(r=>[r.head.name,r.calls.map(c=>c.symbol)])).toEqual([
    ['outer',['register','direct']],['inner',['nested']],
  ])
  expect(await treeBodies({name:'api.ts',md:'interface H { a():void }',digest:''})).toEqual([])
})

it('anchors scoped C++ definitions and calls on the final identifier',async()=>{
  const md='template<> void Bag::Reset(Key& k) { k.reset(); }\nvoid run(Key& k){ lib::Bag::Reset(k); }'
  const parsed=await parseSymbols('bag.cpp',md,true)
  expect(parsed?.items.filter(i=>i.name==='Reset').map(i=>[i.kind,i.line,i.column])).toEqual([
    ['declaration',1,22], ['call',2,29],
  ])
  expect(parsed?.rows?.map(r=>[r.head.name,r.calls.map(c=>c.symbol)])).toEqual([
    ['Reset',['reset']],['run',['Reset']],
  ])
})
