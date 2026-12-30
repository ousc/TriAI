import { ApprovalFrame } from '@/components/kokonutui/ai-tool-approval'
import { Button } from '@/components/ui/Button'

type Props = {
  id?: 'acp' | 'desktop'
  title: string
  detail: string
  finish: (allowed: boolean) => void
}

export function Approval({id='desktop', title, detail, finish}: Props) {
  const deny = () => finish(false)
  return <ApprovalFrame once id={id} title={title} close={deny}>
    {fallback => <>
      <pre dir="auto">{detail}</pre>
      <div className="query-actions">
        <Button type="button" ref={fallback} onClick={deny}>拒绝</Button>
        <Button type="button" className="primary" onClick={()=>finish(true)}>仅允许本次</Button>
      </div>
    </>}
  </ApprovalFrame>
}
