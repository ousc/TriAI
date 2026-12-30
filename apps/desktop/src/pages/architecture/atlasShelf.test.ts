import {it,expect} from 'vitest'
import {projectArchitecture} from './atlasShelf'
import type {Knowledge} from './knowledge'

it('reuses only the exact authorized tree and revision of an imported package',()=>{
 const commit='b'.repeat(40)
 const data:Knowledge={release:'a'.repeat(64),repositories:['one','two'].map(repo=>({repo,commit,files:['main.cc','README']})),
   links:[],warnings:[],architecture:[],hierarchy:['one','two'].map(repo=>({repo,commit,schema:1,config:'default',revision:'r',rules:'v',nodes:[],shared:[]})),
   texts:{['one/'+commit+'/main.cc']:'int main(){}',['one/'+commit+'/other']:'hidden',['two/'+commit+'/README']:'private'}}
 expect(projectArchitecture(data,'one',commit,['README'])).toBeUndefined()
 expect(projectArchitecture(data,'one',commit,['README','extra'])).toBeUndefined()
 expect(projectArchitecture(data,'one',commit,['README','README'])).toBeUndefined()
 expect(projectArchitecture(data,'one','a'.repeat(40),['README','main.cc'])).toBeUndefined()
 expect(projectArchitecture(data,'one',commit,['README','main.cc'])).toEqual({
    architecture:[],hierarchy:[data.hierarchy![0]],texts:{['one/'+commit+'/main.cc']:'int main(){}'}})
})
