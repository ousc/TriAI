import { expect, it } from 'vitest'
import pairs from '../../../../integrations/v1/requests.json'
import invalid from '../../../../integrations/v1/invalid.json'
import { createService, type Operation, type Inputs } from './contracts'

const context = pairs[0].expected
const fixed = (result: unknown) => createService({protocol: 1, async send({id}) { return {id, result} }})
it('accepts all golden pairs and rejects the same negatives as the Agent API', async () => {
  for (const {request: {params}, expected} of pairs) {
    const op = params.name.slice(6) as Operation
    await expect(fixed(expected).call(op, params.arguments as Inputs[Operation])).resolves.toEqual(expected)
  }
  for (const bad of invalid) {
    await expect(fixed(context).call(bad.name.slice(6) as Operation, bad.arguments as Inputs[Operation])).rejects.toThrow('BAD_QUERY')
  }
})
it('pins releases and rules, retains large identifiers and validates correlation', async () => {
  const id = '9999999999999999999999999999999999999999'
  expect((await fixed({...context, targets:[id]}).call('context', {})).targets).toEqual([id])
  for (const patch of [{targets:[Number(id)]},{release:undefined},{workspace:'other'},{rule_version:'other'}]) {
    await expect(fixed({...context,...patch}).call('context', {workspace:'fixture'})).rejects.toThrow('BAD_FRAME')
  }
  expect(() => createService({protocol:2, async send(){}})).toThrow('BAD_PROTOCOL')
  for (const [id, error, expected] of [['1','BUSY','BUSY'], ['2','BUSY','BAD_FRAME'], ['1','OTHER','BAD_FRAME']]) {
    await expect(createService({protocol:1,async send(){ return {id,error} }}).call('context',{})).rejects.toThrow(expected)
  }
  await expect(fixed(context).call('context',{},AbortSignal.abort())).rejects.toThrow('CANCELLED')
})
