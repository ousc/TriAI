import { useEffect, useRef, useState } from 'react'
import { DatabaseZap, LoaderCircle, RefreshCw } from 'lucide-react'
import { Button } from '@/preview/ui/button'
import type { PullActions, PullPin as Target } from '../repositories/pullImport'

type Status = 'missing' | 'pending' | 'existing'
export type KnowledgeActions = Partial<PullActions>

function JoinRow({ label, target, onAddToKnowledge, getKnowledgeStatus }: KnowledgeActions & {
  label: string
  target: Target
}) {
  const { provider, repo, branch, commit } = target
  const [state, setState] = useState<Status | 'checking' | 'adding' | 'failed' | 'unknown'>('checking')
  const [error, setError] = useState('')
  const [reload, refresh] = useState(0)
  const busy = useRef(false)
  const ready = Boolean(repo && branch && commit)
  useEffect(() => {
    if (!ready || busy.current) return
    if (!getKnowledgeStatus) { setState('missing'); return }
    let current = true
    setState('checking')
    getKnowledgeStatus({ provider, repo, branch, commit }).then(
      status => { if (current) setState(status) },
      () => { if (current) setState('unknown') },
    )
    return () => { current = false }
  }, [provider, repo, branch, commit, ready, getKnowledgeStatus, reload])

  async function add() {
    if (busy.current || !ready || !onAddToKnowledge) return
    busy.current = true
    setState('adding')
    setError('')
    try {
      const result = await onAddToKnowledge([target])
      if (result === 'added') setState('pending')
      else if (getKnowledgeStatus) refresh(n => n + 1)
      else setState(result === 'opened' ? 'missing' : 'pending')
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : '加入失败')
      setState('failed')
    } finally {
      busy.current = false
    }
  }

  return <div className="rq-pins pr-pins">
    <span>{label}</span>
    {repo && <bdi>{repo}</bdi>}
    {branch && <bdi><code>{branch}</code></bdi>}
    <code title={commit}>{commit.slice(0, 7)}</code>
    {!ready ? <span>{!repo ? '仓库信息缺失' : '分支信息缺失'}</span>
      : state === 'checking' || state === 'adding' ? <span role="status"><LoaderCircle className="inline animate-spin"/> {state === 'adding' ? '正在加入' : '正在核对'}</span>
      : state === 'existing' ? <span role="status">已收录</span>
      : state === 'missing' && !onAddToKnowledge ? <span>该提交尚未收录</span>
      : state === 'pending' || state === 'unknown' ? <>
        <span role="status">{state === 'pending' ? '已跟踪 · 该提交尚未收录' : '无法读取索引状态'}</span>
        {getKnowledgeStatus && <Button variant="ghost" size="icon" aria-label={'刷新' + label + '索引状态'} onClick={() => refresh(n => n + 1)}><RefreshCw/></Button>}
      </> : <>
        {state === 'failed' && <span role="alert">{error}</span>}
        <Button variant="outline" size="sm" onClick={add}>
          {state === 'failed' ? <><RefreshCw/>重试</> : <><DatabaseZap/>加入知识库</>}
        </Button>
      </>}
  </div>
}

export function KnowledgeJoin({ target, head, ...actions }: KnowledgeActions & { target: Target; head: Target }) {
  if (!actions.onAddToKnowledge&&!actions.getKnowledgeStatus) return null
  const same = target.repo && target.repo === head.repo && target.branch === head.branch && target.commit === head.commit
  return <section className="grid gap-2" aria-label="提交请求知识库">
    <JoinRow {...actions} label={same ? '目标与来源' : '目标'} target={target}/>
    {!same && <JoinRow {...actions} label="来源" target={head}/>}
  </section>
}
