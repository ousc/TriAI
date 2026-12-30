import type {FileEntry} from './library'
import type {Site} from './usageBody'

// Tab-local navigation only. File content and access grants stay with the host.
type Position = {left:number;top:number}
export type Reading = Position & {path:string;raw:boolean}
type Slot='reading'|'expanded'|'tree'|'symbol'
const key=(scope:string,slot:Slot)=>'triai.source.v1.'+slot+'.'+scope
function stored(scope:string,slot:Slot){
  try{return JSON.parse(sessionStorage.getItem(key(scope,slot))??'null') as unknown}
  catch{return null}
}
export function remember(scope:string,slot:Slot,value:Reading|string[]|Position|Site){
  try{sessionStorage.setItem(key(scope,slot),JSON.stringify(value))}
  catch{/* Storage may be disabled or full. */}
}
function offset(n:unknown){return typeof n==='number'&&Number.isFinite(n)&&n>=0?n:0}
export function treePosition(scope:string):Position{
  const row=stored(scope,'tree') as Partial<Position>|number|null
  if(typeof row==='number')return {left:0,top:offset(row)}
  return {left:offset(row?.left),top:offset(row?.top)}
}
export function lastReading(scope:string,paths:string[]):Reading|undefined{
  const row=stored(scope,'reading') as Partial<Reading>|null
  if(typeof row?.path!=='string'||!paths.includes(row.path))return
  return {path:row.path,raw:row.raw===true,left:offset(row.left),top:offset(row.top)}
}
export function expandedFolders(scope:string,paths:string[]){
  const saved=stored(scope,'expanded')
  const opened=new Set<string>()
  if(!Array.isArray(saved)||!saved.length)return opened
  const wanted=new Set(saved)
  for(const path of paths){
    for(let i=path.indexOf('/');i>=0;i=path.indexOf('/',i+1)){
      const folder=path.slice(0,i)
      if(wanted.has(folder))opened.add(folder)
    }
  }
  return opened
}

// Coordinates use the same one-based UTF-16 columns as the source selection.
function checkedSite(file:FileEntry, site?:Site):Site|undefined {
  if (!site || typeof site.symbol!=='string' || !site.symbol.length || site.symbol.length>256 ||
      !/^[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*$/u.test(site.symbol) ||
      !Number.isSafeInteger(site.line) || !site.line || site.line<1) return
  let start=0
  for(let i=1;i<site.line;i++){
    start=file.md.indexOf('\n',start)+1
    if(!start)return
  }
  const end=file.md.indexOf('\n',start)
  const text=file.md.slice(start,end===-1?undefined:end)
  let column:number|undefined
  for(const match of text.matchAll(/[$\u200c\u200d\p{ID_Continue}]+/gu)){
    if(match[0]!==site.symbol || (site.column!==undefined && match.index+1!==site.column))continue
    if(column!==undefined)return
    column=match.index+1
  }
  if(column!==undefined)return {symbol:site.symbol,line:site.line,column}
}
export function rememberSite(scope:string, file:FileEntry, site:Site){
  const checked=checkedSite(file,site)
  if(checked)remember(JSON.stringify([scope,file.name]),'symbol',checked)
}
export function lastSite(scope:string, file:FileEntry) {
  const saved=stored(JSON.stringify([scope,file.name]),'symbol') as Site|undefined
  if(typeof saved?.column!=='number')return
  return checkedSite(file,saved)
}
export function clearSite(scope:string,file:FileEntry){
  try{sessionStorage.removeItem(key(JSON.stringify([scope,file.name]),'symbol'))}
  catch{/* Storage may be disabled. */}
}
