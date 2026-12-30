import {test} from 'node:test'
import assert from 'node:assert/strict'
import {execFile} from 'node:child_process'
import {promisify} from 'node:util'
import {mkdtemp,rm,writeFile} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {extractFFI,ffiLinks} from './dev-ffi.mjs'

const run=promisify(execFile)
async function repository(t,files){
 const repo=await mkdtemp(join(tmpdir(),'triai-abi-'))
 t.after(()=>rm(repo,{recursive:true,force:true}))
 const git=async(...args)=>(await run('git',['-c','user.name=Fixture','-c','user.email=fixture@example.invalid',
  '-c','commit.gpgsign=false','-c','core.hooksPath=/dev/null',...args],
  {cwd:repo,env:{PATH:process.env.PATH,GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1'}})).stdout.trimEnd()
 await git('init','-q')
 for(const [path,text] of Object.entries(files))await writeFile(join(repo,path),text)
 await git('add','.')
 await git('commit','-qm','ABI')
 const pin=await git('rev-parse','HEAD')
 return async path=>({ffi:extractFFI(path,await git('show',pin+':'+path))})
}

test('pinned CJ declarations match native queue definitions in another repo, never a runtime claim',async t=>{
 const consumer=await repository(t,{'queue.cj':`package app
@FastNative
foreign func CjStdSyncStateCas(ptr: CPointer<UInt8>, index: Int64, expected: UInt8, desired: UInt8): Bool
foreign {
    func ReadState(ptr: CPointer<UInt8>): UInt8
}
`})
 const native=await repository(t,{'queue.c':`#include <stdint.h>
#include <stdbool.h>
extern bool CjStdSyncStateCas(uint8_t* ptr, int64_t i, uint8_t expected, uint8_t desired)
{
    if (ptr[i] != expected) return false;
    ptr[i] = desired;
    return true;
}
uint8_t ReadState(uint8_t *p) { return *p; }
`})
 const c=await native('queue.c'),cj=await consumer('queue.cj')
 const links=[...ffiLinks(cj,c)]
 assert.deepEqual(links.map(r=>[r.symbol,r.sourceLine,r.line]),[['CjStdSyncStateCas',3,3],['ReadState',5,9]])
 assert.ok(links.every(r=>r.kind==='FFI'&&r.direction==='outgoing'&&r.evidence==='candidate'))
 assert.deepEqual([...ffiLinks(c,cj)],links.map(r=>({...r,direction:'incoming'})))
})

test('Rust link_name and export_name match external names, not local identifiers',async t=>{
 const rust=await repository(t,{'lib.rs':`unsafe extern "C" {
 #[link_name = "read_state"]
 pub fn load(slot: *const u8) -> u8;
}
#[unsafe(export_name = "save_state")]
pub extern "C" fn save(value: u8) -> u8 { value }
`})
 const cpp=await repository(t,{'native.cpp':`#include <stdint.h>
extern "C" uint8_t read_state(const uint8_t* p) { return *p; }
extern "C" uint8_t save_state(uint8_t);
`})
 const links=[...ffiLinks(await rust('lib.rs'),await cpp('native.cpp'))]
 assert.deepEqual(links.map(r=>[r.symbol,r.direction]),[['read_state','outgoing'],['save_state','incoming']])
})

test('reject comments, data, incompatible signatures and missing external linkage',()=>{
 const source={ffi:extractFFI('app.cj','foreign func transfer(n: Int64): UInt8')}
 assert.equal(source.ffi.length,1)
 for(const [path,text] of [
  ['bad.c','static uint8_t transfer(int64_t n) { return 0; }'],
  ['bad.c','uint8_t transfer(int64_t* n) { return 0; }'],
  ['bad.c','uint8_t transfer(int32_t n) { return 0; }'],
  ['bad.c','int8_t transfer(int64_t n) { return 0; }'],
  ['bad.c','uint8_t transfer(int64_t n, int64_t j) { return 0; }'],
  ['bad.c','uint8_t transfer; /* uint8_t transfer(int64_t n) {} */'],
  ['bad.c','const char* x = "uint8_t transfer(int64_t n) {}";'],
  ['bad.c','#if 0\nuint8_t transfer(int64_t n) {return 0;}\n#endif'],
  ['bad.cpp','uint8_t transfer(int64_t n) { return 0; }'],
  ['bad.rs','pub extern "C" fn transfer(n: i64) -> u8 { 0 }'],
  ['bad.rs','#[no_mangle] pub extern "system" fn transfer(n: i64) -> u8 { 0 }'],
  ['bad.rs','// #[no_mangle] pub extern "C" fn transfer(n: i64) -> u8 { 0 }'],
 ])assert.deepEqual([...ffiLinks(source,{ffi:extractFFI(path,text)})],[],text)
})
