// @vitest-environment node
import {it,expect} from 'vitest'
import {importedTarget} from './importBinding'
import type {FileEntry} from './library'

function probe(path:string,body:string,target:string,text:string){
  const file=(name:string,md:string):FileEntry=>({name,md,digest:name})
  function location(src:string){
    const before=src.slice(0,src.lastIndexOf('add(')).split('\n')
    return {line:before.length,column:before.at(-1)!.length+1}
  }
  return importedTarget(file(path,body),{symbol:'add',...location(body)},file(target,text),{name:'add',...location(text)})
}

const samples:[string,string,string,string][]=[
 ['src/main.ts',"import { add } from './api';\nadd(1)",'src/api.ts','export function add(n:number){}'],
 ['main.ets',"import * as math from './lib/api';\nmath.add(1)",'lib/api.ets','export function add(n:number){}'],
 ['app.js',"import {add} from './lib'; add(1)",'lib/index.js','export function add(x){}'],
 ['lib/main.go','package demo\nfunc f(){add(1)}','lib/math.go','package demo\nfunc add(n int) {}'],
 ['main.php','<?php use function Api\\add; add(1);','lib.php','<?php namespace Api; function add($n){}'],
 ['main.py','from pkg.api import add\nadd(1)','pkg/api.py','def add(n): return n'],
 ['src/main.rs','use crate::math::add; fn f(){add(1);}','src/math.rs','pub fn add(n:i32){}'],
 ['src/main.c','#include "api.h"\nvoid f(){ add(1); }','src/api.h','void add(int x);'],
 ['src/main.cpp','#include "math/api.hpp"\nvoid f(){ math::add(1); }','src/math/api.hpp','namespace math { inline void add(int x) {} }'],
 ['Main.java','import api.Math; class Main { void run(){Math.add(1);} }','api/Math.java','package api; public class Math { public static void add(int n){} }'],
 ['App.java','import api.Math; class Main { void run(Math util){util.add(1);} }','api/Math.java','package api; public class Math { public void add(int n){} }'],
 ['main.cj','import api.math.add\nfunc main(){add(1)}','math.cj','package api.math\npublic func add(n:Int64) {}'],
 ['main.kt','import api.math.add\nfun main(){add(1)}','math.kt','package api.math\nfun add(n:Int) {}'],
 ['main.scala','import api.Math\nobject Main { def main() = Math.add(1) }','Math.scala','package api\nobject Math { def add(n:Int) = n }'],
 ['App.cs','using static Api.Math; class App { void F(){add(1);} }','Math.cs','namespace Api { public class Math { public static void add(int n){} } }'],
 ['main.dart',"import './math.dart'; void main(){add(1);}",'math.dart','void add(int n){}'],
 ['main.sol','import {add} from "./math.sol"; function foo() pure {add(1);}','math.sol','function add(uint n) pure {}'],
]
it.each(samples)('checks exact imports and arity for %s',(path,body,target,text)=>{
  expect(probe(path,body,target,text)).toBe(true)
  expect(probe(path,body.replace('add(1)','add(1,2)'),target,text)).toBe(false)
  expect(probe(path,'add(1)',target,text)).toBe(false)
})
it('rejects wrong paths, comments, unrelated receivers, shadowing and type mismatch',()=>{
  const [path,body,target,text]=samples[0]
  for(const src of ['// '+body,body.replace('./api','../api'),body.replace('add(1)','other.add(1)'),body.replace('add(1)','function run(add){add(1)}'),body.replace('add(1)','add("one")')])
    expect(probe(path,src,target,text)).toBe(false)
})

it('keeps the explicit owner of a C++ specialization in addition to namespace scope',()=>{
  const probeWith=(scope:string)=>probe('main.cpp','#include "api.hpp"\nvoid run(){ '+scope+'add(1); }',
    'api.hpp','namespace lib { template<> void Box::add(int n); }')
  expect(probeWith('lib::Box::')).toBe(true)
  expect(probeWith('lib::')).toBe(false)
  expect(probeWith('lib::Other::')).toBe(false)
})
