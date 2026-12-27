import { expect,it } from 'vitest'
import { createFixture } from './fixture'
import { versions, forVersion } from '../sample'

it('separates sample heads, pinned pages and workspace grants', async () => {
  const a = createFixture()
  const b = createFixture()
  a.setHead(versions[1].commit)
  expect((await b.call('context',{})).release).toBe(versions[0].commit)
  expect((await a.call('context',{})).release).toBe(versions[1].commit)
  const args = {workspace:'fixture',release:versions[0].commit,mode:'exact' as const,text:forVersion(versions[0])[0].name}
  expect((await a.call('search',args)).items[0].label).toBe(args.text)
  expect((await createFixture({empty:true}).call('search',args)).items).toEqual([])
  await expect(a.call('context',{workspace:'elsewhere'})).rejects.toThrow('FORBIDDEN')
  await expect(a.call('context',{release:'missing'})).rejects.toThrow('NO_RELEASE')
})
it('rejects malformed, failing and aborted responses without fallback', async () => {
  const controller = new AbortController()
  const pending = createFixture({delay:10000}).call('context',{},controller.signal)
  controller.abort()
  await expect(pending).rejects.toThrow('CANCELLED')
  await expect(createFixture({error:'BUSY'}).call('context',{})).rejects.toThrow('BUSY')
  await expect(createFixture({respond:()=>({})}).call('context',{})).rejects.toThrow('BAD_FRAME')
})
