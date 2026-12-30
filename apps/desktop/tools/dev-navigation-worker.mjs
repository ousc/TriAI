import {scopedGit} from './dev-scope.mjs'
// Keep WASM optimisation and parser failures outside the request-serving process.
import {git} from './dev-source.mjs'
import {buildNavigation} from './dev-navigation.mjs'
process.once('message',async({dir,repo,commit,baseline,includeDirs})=>{
 try{
  const index=await buildNavigation({dir,repo,commit,baseline,git:scopedGit(git,includeDirs),progress({done,total}){
   if(done===total||done%256===0)process.send?.({done,total})
  }})
  process.send({ready:index.size},()=>process.exit(0))
 }catch{process.exit(1)}
})
process.once('disconnect',()=>process.exit(1))
