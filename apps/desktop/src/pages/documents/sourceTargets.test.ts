import {describe,expect,test} from 'vitest'
import {fileOutline,outline} from './outline'
import {sourceTargets,type ArchiveSymbol} from './sourceTargets'

// Exercise source navigation directly. The archive positions below are input
// fixtures, not evidence that a language's production extractor is complete.
const samples=[
  ['cj','func compute(value: Int64): Int64 {'],
  ['ets ts tsx mts cts mtsx ctsx','function compute(value: number): number {'],
  ['js jsx mjs cjs mjsx cjsx','function compute(value) {'],
  ['c h cc cpp cxx hh hpp hxx m mm','int compute(int value) {'],
  ['rs','fn compute(value: i32) -> i32 {'],
  ['go','func compute(value int) int {'],
  ['java cs','class Worker { int compute(int value) {'],
  ['kt kts','fun compute(value: Int): Int {'],
  ['swift','func compute(_ value: Int) -> Int {'],
  ['py pyi','def compute(value: int) -> int:'],
].flatMap(([extensions,signature])=>extensions.split(' ').map(ext=>({ext,signature})))

describe.each(samples)('source navigation .$ext',({ext,signature})=>{
  const path='src/worker.'+ext
  const python=ext.startsWith('py')
  const lines=[
    (python?'#':'//')+' function ignored() { callInComment() }',
    signature,
    '    '+(python?'#':'//')+' compute(value)',
    '    return consume("🌤 ordinary() 中文", value, convert(value))'+(python?'':';'),
    python?'':signature.startsWith('class ')?'}}':'}',
  ]
  const md=lines.join('\n')
  const token=(line:number,symbol:string,kind:ArchiveSymbol['kind']):ArchiveSymbol=>({
    line,symbol,kind,column:lines[line-1].indexOf(symbol)+1,
  })
  const def=token(2,'compute','declaration'),call=token(4,'convert','call')
  const param=token(2,'value','declaration')
  const masked=[token(1,'ignored','declaration'),token(3,'compute','call'),token(4,'ordinary','call')]
  test('the outline names the declaration and omits calls and non-code',()=>{
    const entries=outline(path,md)
    expect(entries).toContainEqual(expect.objectContaining({name:def.symbol,line:def.line,column:def.column}))
    expect(entries.map(e=>e.name).filter(name=>name!=='Worker')).toEqual(['compute'])
  })
  test('click targets use exact UTF-16 columns, excluding parameters, arguments and ordinary text',()=>{
    const targets=sourceTargets(path,lines)
    expect(targets.get(1)).toBeUndefined()
    expect(targets.get(3)).toBeUndefined()
    expect(targets.get(2)).toContainEqual({name:def.symbol,column:def.column,origin:'candidate'})
    expect(targets.get(2)?.map(t=>t.name)).not.toContain('value')
    expect(targets.get(4)).toEqual([
      {name:'consume',column:lines[3].indexOf('consume')+1,origin:'candidate'},
      {name:'convert',column:call.column,origin:'candidate'},
    ])
  })
  test('only the exact archive position takes priority and cannot enable a masked occurrence',()=>{
    const symbols=[def,param,call,...masked]
    const targets=sourceTargets(path,lines,symbols)
    expect(targets.get(1)).toBeUndefined()
    expect(targets.get(3)).toBeUndefined()
    expect(targets.get(2)).toContainEqual({name:def.symbol,column:def.column,origin:'archive'})
    expect(targets.get(2)?.map(t=>t.name)).not.toContain('value')
    expect(targets.get(4)).toEqual([{name:'convert',column:call.column,origin:'archive'}])
    const names=fileOutline({name:path,md,digest:'fixture',symbols}).map(e=>e.name)
    expect(names).toContain('compute')
    expect(names).not.toContain('ignored')
    expect(names).not.toContain('value')
  })
})

test('a call role overrides a lexical declaration at the same position only',()=>{
  const md='int apply(int input);\nint apply(double input);'
  expect(fileOutline({name:'overload.hpp',md,digest:'fixture',symbols:[
    {line:1,column:5,kind:'call',symbol:'apply'},
  ]}).map(row=>[row.name,row.line])).toEqual([['apply',2]])
})

test('Chinese identifiers after supplementary characters preserve their original UTF-16 columns',()=>{
  const lines=['func 计算(输入: Int64): Int64 {','    /* 🐝 */ return 求和(输入)','}']
  const symbol='求和',column=lines[1].indexOf(symbol)+1
  const wrong=sourceTargets('例子.cj',lines,[{line:2,column:column-1,symbol,kind:'call'}])
  expect(wrong.get(2)).toBeUndefined()
  const targets=sourceTargets('例子.cj',lines,[{line:2,column,symbol,kind:'call'}])
  expect(targets.get(2)).toEqual([{name:symbol,column,origin:'archive'}])
})

test.each([
  ['cj','class Worker { func process<T>(input: T): T { return input } }'],
  ['ets','class Worker { process<T>(input: T): T { return input } }'],
  ['ts','class Worker { process<T>(input: T): T { return input } }'],
  ['js','class Worker { process(input) { return input } }'],
  ['cpp','class Worker { public: template <typename T> T process(T input) { return input; } };'],
  ['java','class Worker { int process(int input) throws IOException { return input; } }'],
  ['kt','fun String.process(input: Int): Int = input'],
  ['go','type Worker struct {}\nfunc (w Worker) process(input int) int { return input }'],
  ['rs','struct Worker;\nimpl Worker { fn process(&self, input: i32) -> i32 { input } }'],
  ['swift','struct Worker { func process(_ input: Int) -> Int { return input } }'],
  ['cs','class Worker { public int process(int input) { return input; } }'],
  ['py','class Worker:\n    def process(self, input):\n        return input'],
])('recognises member signatures without turning parameters into targets in .%s',(ext,body)=>{
  const path='Worker.'+ext
  const lines=body.split('\n'),line=lines.findIndex(row=>row.includes('process'))+1
  const column=lines[line-1].indexOf('process')+1
  expect(outline(path,body)).toContainEqual(expect.objectContaining({name:'process',line,column}))
  const row=sourceTargets(path,lines).get(line)
  expect(row).toContainEqual(expect.objectContaining({name:'process',column}))
  expect(row?.map(t=>t.name)).not.toContain('input')
})

test.each([
  ['cpp','R"msg(int hidden() { fake(); })msg"'],
  ['cj','"""func hidden() { fake() }"""'],
  ['rs','r##"fn hidden() { fake(); }"##'],
  ['js','`function hidden() { fake() }`'],
  ['ts','/fake()/'],
  ['py','"""def hidden(): fake()"""'],
  ['kt','/* outer /* nested */ fun hidden() { fake() } */'],
])('masks language-specific non-code in .%s',(ext,body)=>{
  expect(outline('text.'+ext,body)).toEqual([])
  expect(sourceTargets('text.'+ext,[body]).size).toBe(0)
})
