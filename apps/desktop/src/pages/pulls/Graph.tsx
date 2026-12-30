import { useEffect, useState, useSyncExternalStore } from 'react'
import {CallTree} from './CallTree'
import { ArrowRight, BookOpen, GitFork, LoaderCircle, RefreshCw, X } from 'lucide-react'
import AICitations from '../../components/kokonutui/ai-citations'
import { Button } from '../../components/ui/Button'
import { Disclosure } from '../../components/ui/Disclosure'
import { navigate } from '../../navigation/routes'
import { type Changed, type Provider, type Session } from './client'
import { associate, pins, type Connections, type Edge } from './associations'
import { fetchChanges } from './changes'
import type { KnowledgeActions } from './KnowledgeJoin'
import './Graph.css'

type Props = Pick<KnowledgeActions, 'getKnowledgeStatus'> & {
  session: Session
  repo: string
  headRepo: string
  targetRef: string
  headRef: string
  base: string
  head: string
  files: Changed[]
  provider: Provider
}
type SideResult = { label: string; ref: string; reports: Connections[]; gaps: string[] }

function Gaps({ items }: { items: string[] }) {
  return items.length ? (
    <Disclosure lazy label={'覆盖缺口 · ' + items.length}>
      {items.map((item) => (
        <div key={item}>{item}</div>
      ))}
    </Disclosure>
  ) : null
}

function Linked({ report }: { report: Connections }) {
  const { pin, anchors, labels, edges, gaps } = report
  const context = { workspace: pin.workspace, release: pin.release }
  const groups = new Map<string, Edge[]>()
  for (const edge of edges) {
    if (!groups.has(edge.layer)) groups.set(edge.layer, [])
    groups.get(edge.layer)!.push(edge)
  }
  const entity = (id: string, title?: string) => (
    <Button title={id} onClick={() => navigate({ page: 'knowledge', context, selection: id })}>
      <bdi>{title || labels.get(id) || id}</bdi>
    </Button>
  )
  const renderGroup=(group:string,items:Edge[])=> (
        <Disclosure key={group} lazy defaultOpen={items.length < 5 && items[0]?.depth===0} label={group + ' · ' + items.length}>
          {items.map((e, i) => (
            <div key={i} className="pr-link-row">
              {e.depth > 0 && <span>{e.depth} 跳</span>}
              {e.fragment ? <bdi>{e.fragment}</bdi> : entity(e.from)}
              <ArrowRight size={14} aria-hidden />
              {e.destination ? <bdi>{e.destination}</bdi> : entity(e.to)}
              {e.detail && <span>{e.detail}</span>}
              {e.site && entity(e.site, '调用点')}
              {e.honey && (
                <AICitations
                  source={{
                    ...context,
                    honey_id: e.honey,
                    title: [
                      e.fragment || labels.get(e.from) || e.from,
                      e.destination || labels.get(e.to) || e.to,
                    ].join(' → '),
                  }}
                  onOpen={({ honey_id }) => navigate({ page: 'honey', context, selection: honey_id })}
                />
              )}
            </div>
          ))}
        </Disclosure>
  )
  const documents=[...groups].filter(([,items])=>items.some(edge=>edge.fragment))
  const relations=[...groups].filter(([,items])=>items.every(edge=>!edge.fragment))
  return (
    <Disclosure
      defaultOpen
      lazy
      label={[pin.profile.slice(0, 12), pin.slot, pin.release.slice(0, 12)].filter(Boolean).join(' · ')}
      title={[pin.profile, pin.release].join(' · ')}
    >
      {anchors.length > 0 && (
        <Disclosure lazy defaultOpen={anchors.length < 6} label={'变更位置 · ' + anchors.length}>
          {anchors.map((a, i) => (
            <div key={i} className="pr-link-row">
              <span>{a.kind}</span>
              {a.kind === '文档' ? <bdi>{a.name}</bdi> : entity(a.id, a.name)}
              <bdi>
                {a.file} · L{a.line}
              </bdi>
            </div>
          ))}
        </Disclosure>
      )}
      {documents.length>0&&<h2><BookOpen/>关联文档</h2>}
      {documents.map(([group,items])=>renderGroup(group,items))}
      <CallTree report={report}/>
      {relations.map(([group,items])=>renderGroup(group,items))}

      <Gaps items={[...gaps]} />
    </Disclosure>
  )
}

function Trace({ session, repo, headRepo, targetRef, headRef, getKnowledgeStatus, base, head, files, provider }: Props) {
  const [run, setRun] = useState(0)
  const [rows, setRows] = useState<SideResult[]>([])
  const [progress, setProgress] = useState('')
  const [controller, setController] = useState<AbortController>()
  useEffect(() => {
    const job = new AbortController()
    const { signal } = job
    const cancel = () => job.abort()
    session.grant.addEventListener('abort', cancel, { once: true })
    setController(job)
    setRows([])
    setProgress('查找索引')
    async function load() {
      const shared = !getKnowledgeStatus && repo && repo === headRepo ? await pins(session, repo, [base, head], signal) : undefined
      for (const side of ['base', 'head'] as const) {
        signal.throwIfAborted()
        const label = side === 'base' ? '基线' : '提交'
        const ref = side === 'base' ? base : head
        const sourceRepo = side === 'base' ? repo : headRepo
        const branch = side === 'base' ? targetRef : headRef
        // Only the URL-bound native catalog can map owner/name to a short local name.
        // Check the merge-base itself, never substitute the current target tip.
        const verified = sourceRepo && branch && getKnowledgeStatus
          ? await getKnowledgeStatus({ provider, repo: sourceRepo, branch, commit: ref }).catch(() => undefined)
          : undefined
        signal.throwIfAborted()
        const shortName = verified === 'existing' ? sourceRepo.split('/').at(-1) : undefined
        const available = shared ?? (sourceRepo ? await pins(session, sourceRepo, [ref], signal, shortName) : [])
        const matches = available.filter((p) => p.ref === ref)
        const gaps = new Set<string>()
        const reports: Connections[] = []
        const progress = (text: string) => {
          if (!signal.aborted) setProgress(label + ' · ' + text)
        }
        if (!sourceRepo) gaps.add('仓库来源缺失')
        else if (!matches.length) gaps.add(side === 'base' ? '共同祖先尚未收录' : '该提交尚未收录')
        else {
          progress('核对原文')
          const sources = await fetchChanges(files, sourceRepo, provider, ref, side, gaps, signal)
          if (sources.size)
            for (const pin of matches) {
              signal.throwIfAborted()
              try {
                reports.push(await associate(session, pin, sources, signal, progress))
              } catch {
                signal.throwIfAborted()
                gaps.add(pin.release.slice(0, 12) + ' · 无法读取关联')
              }
            }
        }
        signal.throwIfAborted()
        setRows((old) => [...old, { label, ref, reports, gaps: [...gaps] }])
      }
    }
    void load()
      .then(
        () => {
          if (!signal.aborted) setProgress('')
        },
        () => {
          if (!signal.aborted) setProgress('索引不可用')
        },
      )
      .finally(() => {
        if (!signal.aborted) setController(undefined)
      })
    return () => {
      cancel()
      session.grant.removeEventListener('abort', cancel)
    }
  }, [session, repo, headRepo, targetRef, headRef, getKnowledgeStatus, base, head, files, provider, run])
  return (
    <section className="pr-graph">
      <div className="pr-link-row">
        <GitFork size={16} aria-hidden />
        <strong>知识关联</strong>
        {controller && <LoaderCircle size={14} className="animate-spin" aria-hidden />}
        <span role="status">{progress}</span>
        {controller ? (
          <Button
            onClick={() => {
              controller.abort()
              setController(undefined)
              setProgress('已停止')
            }}
          >
            <X size={14} />
            停止
          </Button>
        ) : (
          <Button onClick={() => setRun((v) => v + 1)}>
            <RefreshCw size={14} />
            刷新
          </Button>
        )}
      </div>
      {rows.map((row) => (
        <Disclosure
          lazy
          defaultOpen
          label={row.label + ' · ' + row.ref.slice(0, 12)}
          key={row.label}
          title={row.ref}
        >
          {row.reports.map((r) => (
            <Linked report={r} key={JSON.stringify([r.pin.release, r.pin.slot])} />
          ))}
          {!row.reports.length &&
            (row.gaps.length ? row.gaps.map((g) => <div key={g}>{g}</div>) : '无变更行')}
          {!!row.reports.length && <Gaps items={row.gaps} />}
        </Disclosure>
      ))}
    </section>
  )
}

export function Graph(props: Props) {
  const { session, provider, repo, head, base } = props
  const epoch = useSyncExternalStore(session.subscribe, session.epoch)
  if (session.status() !== 'connected') return <span>索引未连接</span>
  return <Trace key={[provider, repo, props.headRepo, head, base, epoch].join('/')} {...props} />
}
