import { expect, it } from 'vitest'
import pair from '../../../../crates/daemon/local-pair.json'
import { localReply } from './local'

it('decodes the local Rust fixture and rejects mismatched frames', () => {
  const frame = {...pair.request,op:'job_events' as const}
  expect(localReply(frame,pair.reply).sequence).toBe('90071992547409931234568')
  for (const wrong of [
    {...pair.reply,id:'other'},
    {...pair.reply,result:{...pair.reply.result,sequence:99}},
    {...pair.reply,result:{...pair.reply.result,unexpected:true}},
    {...pair.reply,error:'BUSY'}
  ]) expect(() => localReply(frame,wrong)).toThrow('BAD_FRAME')
})

it('accepts write receipts without a release and rejects extra fields', () => {
  const pin = {workspace:'w',release:'old'}
  const proposal = {id:'1',op:'propose' as const,args:{...pin,proposal:'p'}}
  const decision = {id:'2',op:'review_decide' as const,args:{...pin,revision:'1',decision:'d'}}
  const proposed = {id:'1',result:{proposal_id:'confirmed'}}
  const queued = {id:'2',result:{job_id:'next'}}
  expect(localReply(proposal,proposed)).toEqual(proposed.result)
  expect(localReply(decision,queued)).toEqual(queued.result)
  expect(() => localReply(proposal,{id:'1',result:{...proposed.result,release:'old'}})).toThrow('BAD_FRAME')
  expect(() => localReply(decision,{id:'2',result:{...queued.result,release:'new'}})).toThrow('BAD_FRAME')
})

it('requires echoed pins on review and on both sides of a comparison', () => {
  const pin = {workspace:'w',release:'old'}
  const review = {id:'1',op:'review_queue' as const,args:pin}
  const result = {release:'old',candidates:[],next_cursor:null}
  expect(localReply(review,{id:'1',result})).toEqual(result)
  expect(() => localReply(review,{id:'1',result:{...result,release:'new'}})).toThrow('BAD_FRAME')
  expect(() => localReply(review,{id:'1',result:{candidates:[],next_cursor:null}})).toThrow('BAD_FRAME')
  const compare = {id:'2',op:'compare' as const,args:{...pin,other_release:'new'}}
  const diff = {release:'old',other_release:'new',differences:[],next_cursor:null}
  expect(localReply(compare,{id:'2',result:diff})).toEqual(diff)
  for (const wrong of [{release:'new'},{other_release:'old'}]) {
    expect(() => localReply(compare,{id:'2',result:{...diff,...wrong}})).toThrow('BAD_FRAME')
  }
})
