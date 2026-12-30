import {expect,it} from 'vitest'
import {organizations} from './organizations.mjs'

it('groups by remote namespace independently of names and order',()=>{
  const input=[
    {repo:'shared_1',web:'https://example.org/team/one'},
    {repo:'shared_2',url:'git@example.org:other/two.git'},
    {repo:'unrelated',url:'ssh://git@example.org/team/child/three.git'},
  ]
  const result=[{label:'team',names:['shared_1','unrelated']},{label:'other',names:['shared_2']}]
  expect(organizations(input)).toEqual(result)
  expect(organizations(input.reverse())).toEqual(result)
})
it('keeps distinct hosts separate and does not guess local ownership',()=>{
  const rows=organizations([{repo:'pkg',web:'https://one.org/team/pkg'},
    {repo:'pkg2',url:'https://two.org/team/pkg2'},{repo:'team_three',url:'/tmp/team/three'}])
  expect(rows.map(r=>r.label).sort()).toEqual(['one.org/team','two.org/team','组织未知'])
})

import {connectivity} from './organizations.mjs'
it('follows indirect internal paths and keeps unrelated, pending and external-only distinct',()=>{
  const orgs=[{label:'one',names:['a','b','c','d','e','f']},{label:'two',names:['g']}]
  const edge=(source,target,status='verified')=>({source,target,status})
  const [one]=connectivity(orgs,[edge('a','b'),edge('c','b'),edge('c','d','candidate'),edge('e','g'),edge('f','f')])
  expect(one.sections.every(section=>!('label' in section))).toBe(true)
  expect(one.sections.map(s=>s.names)).toEqual([['a','b','c'],['e'],['d'],['f']])
})
