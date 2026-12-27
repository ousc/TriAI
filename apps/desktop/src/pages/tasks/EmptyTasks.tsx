import {BrandScene} from '../../ui/brand'
import {Notice} from '../../ui/Controls'

export function EmptyTasks(){
  return <div className="aux-line">
    <BrandScene variant="sync" staticFrame style={{width:96}}/>
    <Notice>暂无任务</Notice>
  </div>
}
