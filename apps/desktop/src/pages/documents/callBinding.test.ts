// @vitest-environment node
import {describe,expect,it} from 'vitest'
import {resolveLocal} from './callBinding'
import {sourceTokens} from './sourceTokens'

function bind(name:string,md:string){
  // Brackets identify the call and candidate heads, without annotating the parser.
  const markers=[...md.matchAll(/([@~])add/g)]
  const source=md.replace(/[@~]add/g,' add')
  const tokens=sourceTokens(name,source).filter(t=>t.name==='add')
  const heads=tokens.filter((_,i)=>markers[i][1]==='@')
  const call=tokens[markers.findIndex(m=>m[1]==='~')]
  const found=resolveLocal({name,md:source,digest:''},{...call,symbol:'add'},heads)
  return found?heads.indexOf(found):-1
}
describe('same-file bindings',()=>{
  it('resolves enqueue to the method in its own generic type',()=>{
    expect(bind('queue.cj',`
      class Block<E> { public func @add(element:E): Bool { false } }
      public class ConcurrentLinkedQueue<E> <: Collection<E> {
        public func enqueue(element:E): Bool { ~add(element) }
        public func @add(element:E): Bool { true }
        public func @add(element:String): Bool { false }
      }
    `)).toBe(1)
  })
  it.each([
    ['x.c','void @add(int x) {} void run(int value) { ~add(value); }'],
    ['x.cpp','class A { void @add() {} void run(){ this->~add(); } };'],
    ['x.kt','class A { fun @add() {} fun run(){ ~add() } }'],
    ['x.java','class A { void @add() {} void run(){ this.~add(); } }'],
    ['x.ts','class A { @add() {} } function run(a:A){ a.~add() }'],
    ['x.js','class A { @add() {} run(){ this.~add() } }'],
    ['x.cs','class A { void @add() {} void run(A obj){ obj.~add(); } }'],
    ['x.rs','impl A { fn @add(&self) {} fn run(&self){ self.~add(); } }'],
    ['x.go','func (a A) @add() {}\nfunc (a A) run(){ a.~add() }'],
    ['x.py','class A:\n    def @add(self): pass\n    def run(self):\n        self.~add()'],
    ['x.swift','class A { func @add() {} func run(){ self.~add() } }'],
    ['x.ets','class A { @add(x: string) {} run(){ this.~add("hi") } }'],
  ])('checks receiver/lexical visibility for %s',(path,body)=>expect(bind(path,body)).toBe(0))
  it.each([
    ['x.cj','class A { func @add() {} } class B { func run(){ ~add() } }'],
    ['x.ts','class A { @add() {} } function run(arg:any){ arg.~add() }'],
    ['x.js','function @add() {} function run(addCallback){ const addLocal = 3; other.~add() }'],
    ['x.rs','fn @add(a:i32) {} fn run(){ ~add() }'],
    ['x.kt','fun @add(x:String) {} fun run(){ ~add(42) }'],
    ['x.ts','function @add(x:number) {} function @add(x:string) {} function run(x){ ~add(x) }'],
    ['x.ts','function @add() {} function run(addFn:any){ unknown.method.~add() }'],
  ])('rejects mismatched or ambiguous %s',(path,body)=>expect(bind(path,body)).toBe(-1))
  it('rejects parameter or block shadowing',()=>{
    for(const md of ['function add() {} function run(add){ add() }','function add() {} function run(){ let add = cb; add() }']){
      const tokens=sourceTokens('x.js',md).filter(t=>t.name==='add')
      expect(resolveLocal({name:'x.js',md,digest:''},{...tokens[2],symbol:'add'},[tokens[0]])).toBeUndefined()
    }
  })
})
