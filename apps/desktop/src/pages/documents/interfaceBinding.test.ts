// @vitest-environment node
import {describe,expect,it} from 'vitest'
import {implementsMethod,interfaceAt} from './interfaceBinding'
import {sourceTokens} from './sourceTokens'

function sample(name:string,md:string){
  const file={name,md,digest:''}
  const head=sourceTokens(name,md).find(t=>t.name==='add')!
  return {file,head}
}
describe('explicit implementation edges',()=>{
  const b=sample('queue.cj','package std.collection\npublic interface Queue<T> <: Collection<T> {\n func add(element: T): Unit\n}')
  it('binds Queue<T> through direct specialization and checks the original token',()=>{
    expect(interfaceAt(b.file,b.head)).toBe('Queue')
    expect(interfaceAt(b.file,{...b.head,column:b.head.column+1})).toBeUndefined()
    for(const [signature,expected] of [
      ['class ArrayQueue<E> <: Queue<E> { public func add(value: E): Unit {} }',true],
      ['class IntQueue <: Queue<Int64> { public func add(value: Int64): Unit {} }',true],
      ['class ConcurrentLinkedQueue<E> <: Collection<E> { public func add(element: E): Bool {} }',false],
      ['class Store<T> <: Collection<Queue<T>> { func add(element: T): Unit {} }',false],
      ['class Store<T> <: Queue<T> { func add(element: T): Bool {} }',false],
      ['class Store<T> <: Queue<T> { func add(element: Int64): Unit {} }',false],
      ['class Store<T> <: Queue<T> { func add(element: T, extra: T): Unit {} }',false],
      ['class Store<T> <: Queue<T> { func f(){add(element)} }',false],
      ['class Store<T> { /* <: Queue<T> */ func add(element: T): Unit {} }',false],
    ] as const){
      const a=sample('impl.cj','package std.collection\n'+signature)
      expect(implementsMethod(b.file,b.head,a.file,a.head),signature).toBe(expected)
    }
  })
  it('does not confuse equal names across packages',()=>{
    const a=sample('impl.cj','package other\nclass Store<T> <: Queue<T> { func add(element: T): Unit {} }')
    expect(implementsMethod(b.file,b.head,a.file,a.head)).toBe(false)
  })
  it.each([
    ['py','class Queue(Protocol):\n    def add(self, n: int) -> None: ...',"class List(Queue):\n    def add(self, value: int) -> None:\n        self.values.append(value)"],
    ['go','package list\ntype Queue interface { add(int) }','package list\nvar _ Queue = (*List)(nil)\nfunc (l *List) add(n int) {}'],
    ['dart','abstract class Queue { void add(int n); }','class List implements Queue { void add(int n) {} }'],
    ['java','interface Queue<T> { void add(T item); }','class List implements Queue<String> { public void add(String value) {} }'],
    ['cs','interface Queue { void add(int value); }','class List : Queue { public void add(int n) {} }'],
    ['kt','interface Queue { fun add(item:Int) }','class List: Queue { override fun add(n:Int) {} }'],
    ['swift','protocol Queue { func add(_ value:Int) }','struct List: Queue { func add(_ n:Int) {} }'],
    ['rs','trait Queue { fn add(&self, item: u32); }','impl Queue for List { fn add(&self, n: u32) {} }'],
    ['ts','interface Queue<T> { add(n:T):void }',"import {Queue} from './base'; class List implements Queue<number> { add(value:number):void {} }"],
    ['cpp','struct Queue { virtual void add(int n) = 0; };','struct List: public Queue { void add(int n) override {} };'],
    ['scala','trait Queue { def add(value:Int): Unit }','class List extends Queue { override def add(item:Int): Unit = {} }'],
    ['ets','interface Queue { add(value:number): void }','class List implements Queue { add(n:number): void {} }'],
    ['php','interface Queue { public function add(int $x): void; }','class List implements Queue { public function add(int $n): void {} }'],
  ])('checks explicit %s membership and signatures',(ext,contract,implementation)=>{
    const d=sample('base.'+ext,contract)
    const a=sample('impl.'+ext,implementation)
    expect(interfaceAt(d.file,d.head)).toBe('Queue')
    expect(implementsMethod(d.file,d.head,a.file,a.head)).toBe(true)
    const unrelated=sample('other.'+ext,implementation.replaceAll('Queue','Other'))
    expect(implementsMethod(d.file,d.head,unrelated.file,unrelated.head)).toBe(false)
  })
})
