import {it,expect} from 'vitest'
import type {StackItem,StackFeature} from './stackModel'
import {stackFeatures} from './stackFeatures'

it('keeps document requirements separate from actual source declarations and versions',()=>{
  const texts={
    'one/v2/README_zh.md':'# 项目\n本仓提供了一个持续集成命令行工具。\n├── src\n│   └── plugin  # 构建入口\n接口层：\n- FFI：工具接口',
    'one/v2/src/a.cpp':'// extern "C" {\n#include <a.h>\n/* example\nextern "C" {\n*/\nconst char *src = R"code(\nextern "C" {\n)code";',
    'one/v2/src/plugin/lib.cj':'package xyz\nforeign {',
    'one/v2/docs/env.md':'| 依赖构建工具 | source |\n| cc: >1 | ✅ |',
    'one/v2/test/foo.h':'extern "C" {',
    'one/v1/old.cj':'package old\nforeign {',
  }
  const snap={repositories:[{repo:'one',commit:'v2',files:Object.keys(texts).map(k=>k.slice(7))}],
    links:[],warnings:[],release:'run',texts}
  const item:StackItem={id:'0',name:'x',role:'',kind:'库',sources:[{repo:'one',commit:'v2',path:'src/plugin/lib.cj',line:1,text:'package xyz'}],files:['src/plugin/lib.cj'],dependencies:[]}
  const items=new Map([['0',item]]),apis=new Map<string,StackFeature>(),tools=new Map<string,StackFeature>()
  const intro=stackFeatures(snap,'one',items,tools,apis)
  expect(intro.summarySource?.line).toBe(2)
  expect([...apis.values()].map(a=>a.name)).toEqual(['FFI','foreign'])
  expect([...tools.values()].map(a=>a.name)).toEqual(['C++','仓颉'])
  expect(intro.libraries?.map(a=>a.name)).toEqual(['cc'])
  expect(intro.roles.get('src/plugin')?.source.line).toBe(4)
  expect(item.role).toContain('构建入口')
  expect(item.dependencies).toEqual([])
  for(const f of [...apis.values(),...tools.values()])for(const s of f.sources){
    expect((texts as Record<string,string>)[s.repo+'/'+s.commit+'/'+s.path].split('\n')[s.line-1]).toBe(s.text)
  }
})

it('exposes CLI entries only when both manifest and script are present',()=>{
  const texts={'p/c/package.json':'{"bin":{"tool":"./cli.js","missing":"./missing.js"}}',
    'p/c/cli.js':'export function run() {}','p/c/README.md':'> - \x60codec\x60 的使用主体是库'}
  const pin={repo:'p',commit:'c',files:['package.json','cli.js','README.md']}
  const tools=new Map<string,StackFeature>()
  const a=stackFeatures({repositories:[pin],links:[],warnings:[],release:'r',texts} as Parameters<typeof stackFeatures>[0],'p',new Map(),tools,new Map())
  expect([...tools.values()].map(x=>x.name)).toEqual(['tool','JavaScript'])
  expect(a.libraries?.map(x=>x.name)).toEqual(['codec'])
})

it('assigns a directory overview only to the sole expanded subtree',()=>{
  const readme=['## Layer','### Introduction','This package provides a data source.','### Directory','~~~text','├── a','│   └── lib','└── b','~~~']
  const check=(lines:string[])=>{
    const input={repositories:[{repo:'repo',commit:'v',files:['a/lib/a.c','b/lib/b.c','README.md']}],texts:{'repo/v/README.md':lines.join('\n')},links:[],release:'rev',warnings:[]}
    return stackFeatures(input,'repo',new Map(),new Map(),new Map()).roles
  }
  expect(check(readme).get('a')?.source.line).toBe(3)
  expect(check(readme).has('b')).toBe(false)
  readme.splice(-1,0,'    └── lib')
  expect(check(readme).size).toBe(0)
})
