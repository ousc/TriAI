// Isolated Vite entry used only by browser.cjs. No sample/desktop imports it.
import { createRoot } from 'react-dom/client'
import '../../../style.css'
import '../../overview/workspace.css'
import { CallHierarchy } from '../../calls/CallHierarchy'
import { EventTimeline } from '../../calls/EventTimeline'
import { ComparePage } from '../../compare/ComparePage'
import { calls, context, events, matrix } from './inputs'

const mode=location.search.slice(1)
const data=mode==='events'?events():[]
performance.mark('reader-start')
createRoot(document.getElementById('root')!).render(<section>
  {mode==='events'?<EventTimeline context={context} events={data}/>:
    mode==='matrix'?<ComparePage context={context} host={matrix}/>:
    <CallHierarchy context={context} host={calls}/>}
</section>)
