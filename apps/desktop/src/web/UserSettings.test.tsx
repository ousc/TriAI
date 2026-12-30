import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import {afterEach,expect,test,vi} from 'vitest'
import {Account,UserSettings} from './UserSettings'

afterEach(()=>{cleanup();vi.unstubAllGlobals()})
const me={name:'owner',id:'owner',admin:true,enabled:true,expires:100,rights:['read']}
const member={...me,id:'reader',name:'reader',admin:false,platform:'github/reader',memberRights:['read'],version:'v1'}

test('member cannot open user management or fetch users',()=>{
 const fetch=vi.fn()
 vi.stubGlobal('fetch',fetch)
 render(<Account.Provider value={member}><UserSettings/></Account.Provider>)
 expect(fetch).not.toHaveBeenCalled()
 expect(screen.queryByText('用户管理')).toBeNull()
})
test('role changes are staged before saving and own account cannot be edited',async()=>{
 const fetch=vi.fn(async(_url:string,{body}:{body:string})=>Response.json({result:[me,{...member,admin:!!JSON.parse(body).admin}]}))
 vi.stubGlobal('fetch',fetch)
 render(<Account.Provider value={me}><UserSettings/></Account.Provider>)
 fireEvent.click(await screen.findByRole('button',{name:'管理'}))
 fireEvent.click(screen.getByRole('switch',{name:'管理员'}))
 expect(fetch).toHaveBeenCalledTimes(1)
 fireEvent.click(screen.getByRole('button',{name:/设为管理员/}))
 await waitFor(()=>expect(screen.queryByRole('dialog')).toBeNull())
 expect(JSON.parse(fetch.mock.calls[1][1].body)).toMatchObject({op:'save',admin:true,id:'reader',version:'v1'})
})
