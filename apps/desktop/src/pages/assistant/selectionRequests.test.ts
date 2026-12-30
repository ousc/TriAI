import {expect,it} from 'vitest'
import {selectionRequests} from './selectionRequests'
const frame=(action:string)=>'```triai_desktop\n'+JSON.stringify({action,args:{}})+'\n```'
it('handles adjacent selection reads within the action budget',()=>{
 expect(selectionRequests(frame('source.search')+'\n'+frame('source.inspect'))).toHaveLength(2)
 expect(selectionRequests(frame('source.search').repeat(5))).toBeUndefined()
})
it('never interprets mixed writes, commentary or malformed frames as batch reads',()=>{
 for(const tail of [frame('source.relate'),frame('source.link'),'comment','```','{}']){
  expect(selectionRequests(frame('source.read')+tail)).toBeUndefined()
 }
})
