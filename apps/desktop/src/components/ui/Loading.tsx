import Loader from '../kokonutui/loader'
import './loading.css'

export function Loading({title,screen=false}:{title:string;screen?:boolean}){
 return <Loader role="status" title={title} size="sm" className={screen?'tri-loading tri-loading-screen':'tri-loading'}/>
}
