import {describe,expect,it} from 'vitest'
import {stackSamples} from './stackSamples'

function sample(files:Record<string,string>){
  const texts=Object.fromEntries(Object.entries(files).map(([p,t])=>['r/v/'+p,t]))
  return stackSamples('r','v',new Set(Object.keys(files)),texts)
}

describe('component source previews',()=>{
  it('rejects partial parameter lists, function calls and unterminated blocks',()=>{
    expect(sample({
      'lib/type.h':'void work(\n    struct Record* record);\n// other declaration\n',
      'app/main.c':'main();',
      'src/examples.cpp':'/*\npublic struct Quoted {}\n*/',
      'lib/string.cpp':'auto s=R"(\nstruct NotCode {};\n)";',
      'api/partial.cj':'public class Unfinished {\n  public func f() { }',
    })).toEqual([])
  })
  it('ends at the declaration and keeps the original range',()=>{
    const [item]=sample({'api/data.h':'#pragma once\nenum class Status {\n  Ready, Paused\n};\n// another type'})
    expect(item.name).toBe('Status')
    expect(item.sources[0]).toMatchObject({line:2,endLine:4,text:'enum class Status {\n  Ready, Paused\n};'})
  })
  it('prefers a complete public declaration over an earlier private one',()=>{
    const [item]=sample({'a/a.h':'class Internal {};','z/z.cj':'public func getValue() {\n  return 42\n}'})
    expect(item.name).toBe('getValue')
  })
})
