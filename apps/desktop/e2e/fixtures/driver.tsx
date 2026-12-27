import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { App } from '../../src/App'
import { createFixture } from '../../src/api/fixture'
import type { Service } from '../../src/api/contracts'
import { navigate, parseRoute, type Route } from '../../src/navigation/routes'
import { sampleHost } from '../../src/pages/overview/sampleHost'

export function reset() {
  cleanup()
  history.replaceState(null,'','/')
}

type Event = {step:string; state:'passed'|'failed'; page?:string; release?:string}
export function start(name:string, route:Route, mode:'unpublished'|'unavailable'|'ready'='ready') {
  reset()
  const events:Event[]=[]
  const host=sampleHost()
  const ready=createFixture()
  navigate(route)
  // UNAVAILABLE originates in the transport, not the protocol error enum.
  let endpoint = mode==='ready' ? ready : mode==='unpublished' ? createFixture({error:'NO_RELEASE'}) :
    createFixture({respond(){throw Error('connection closed')}})
  const service:Service={call:(op,args,signal)=>endpoint.call(op,args,signal)}
  render(<App workspaceHost={host} service={service}/>)
  async function step(label:string,run:()=>void|Promise<void>) {
    let state:Event['state']='failed'
    try {
      await run()
      state='passed'
    } finally {
      const current=parseRoute(location.hash)
      events.push({step:label,state,page:current?.page,release:current?.context?.release})
      // A synthetic DOM trace cannot certify a native frame. Never persist
      // the DOM, clipboard, query, file path or raw service exception.
      const dir=process.env.TRIAI_E2E_ARTIFACTS
      const trace={host:'sample-jsdom',scenario:name,events}
      if (dir) {
        mkdirSync(dir,{recursive:true})
        writeFileSync(join(dir,name+'.json'),JSON.stringify(trace,null,2)+'\n')
      }
      if (state==='failed') console.error(JSON.stringify(trace))
    }
  }
  return {
    step,events,host,
    restore(){endpoint=ready},
    async click(label:string){fireEvent.click(await screen.findByRole('button',{name:label}))},
    check(page:Route['page'],release:string) {
      const actual=parseRoute(location.hash)
      if (actual?.page!==page || actual.context?.release!==release || actual.context.workspace!=='fixture')
        throw Error('unexpected page or release')
    },
  }
}
