import {Button as UiButton} from '../../components/ui/Button'
import { useEffect, useState, type ReactNode } from 'react'
import { ArrowRight, FolderGit2, GitCommitHorizontal, Layers, Plus, RefreshCw } from 'lucide-react'
import {ServiceError, type ErrorCode, type Release} from '../../api/contracts'
import {Feedback} from '../../ui/feedback/Feedback'
import Loader from '../../components/kokonutui/loader'
import { navigate } from '../../navigation/routes'
import { Notice } from '../../ui/Controls'
import { BrandScene } from '../../ui/brand'
import './workspace.css'

// A host adapter resolves local overview.summary into this projection. The UI
// never derives coverage or review decisions from the current working tree.
type Publication = {
  active_release:string
  published_generation:string
  target_generation:string|null
  pending:boolean
  rule_version:string
  repositories:string
  coverage:'complete'|'partial'|'unknown'
  failures:string
  candidates:string
  index_ready:boolean
}
export type Summary = Release & {
  publication?:Publication
  mounts: readonly {
    slot: string
    repository: string
    commit: string
    languages: readonly { name: string; coverage: 'complete' | 'partial' | 'unknown' }[]
  }[]
  pending: string | null
  target: { id: string; status: 'building' | 'failed' } | null
}
export type ReadOverview = (scope: Release, signal: AbortSignal) => Promise<Summary>

export function Unpublished({onCheck}: {onCheck?:()=>void} = {}) {
  return <div className="overview-welcome">
    <BrandScene/>
    <div className="overview-start">
      <div role="status"><h2><FolderGit2 aria-hidden="true"/>尚未发布首个版本</h2></div>
      {onCheck
        ? <UiButton type="button" className="primary" onClick={onCheck}><RefreshCw aria-hidden="true"/>检查首个发布</UiButton>
        : <UiButton type="button" className="primary" onClick={() => navigate({page:'repositories'})}><Plus aria-hidden="true"/>添加仓库</UiButton>}
    </div>
  </div>
}

export function ReleaseTitle({children}: {children:ReactNode}) {
  return <h2 className="overview-title"><BrandScene variant="honey" staticFrame/><span>{children}</span></h2>
}

function PublicationStatus({scope,data,refresh}:{scope:Release;data:Publication;refresh:()=>void}){
  // The requested release owns the counts. Generations describe the active
  // head and desired target, which can both differ from the version on screen.
  return <section className="publication-status" aria-label="发布概览">
    <div className="workspace-line">
      <span><Layers aria-hidden/>知识库状态</span>
      <UiButton type="button" onClick={refresh}><RefreshCw aria-hidden/>刷新</UiButton>
    </div>
    <dl>
      <div><dt>仓库数</dt><dd>{data.repositories}</dd></div>
      <div><dt>覆盖范围</dt><dd>{{complete:'完整',partial:'部分',unknown:'未知'}[data.coverage]}</dd></div>
      <div><dt>候选数</dt><dd>{data.candidates}</dd></div>
      <div><dt>更新失败</dt><dd>{data.failures}</dd></div>
      <div><dt>文本索引</dt><dd>{data.index_ready?'已就绪':'未就绪'}</dd></div>
    </dl>
    <div className="workspace-line">
      <span>{data.active_release===scope.release?'当前版本':'历史版本'} · 第 {data.published_generation} 代</span>
      {data.target_generation!==null&&<span>目标 · 第 {data.target_generation} 代 · {data.pending?'待发布':'已发布'}</span>}
      {data.active_release!==scope.release&&<UiButton type="button" onClick={()=>navigate({
        page:'overview',context:{workspace:scope.workspace,release:data.active_release},
      })}>切换至活动发布<ArrowRight aria-hidden/></UiButton>}
    </div>
  </section>
}

export function Overview({context, read, ruleVersion}: {context: Release; read: ReadOverview;ruleVersion?:string}) {
  const [attempt, setAttempt] = useState(0)
  const [result, setResult] = useState<Summary | null | ErrorCode | 'error'>(null)
  const {workspace, release} = context
  useEffect(() => {
    const request = new AbortController()
    setResult(null)
    async function load() {
      try {
        const summary = await read({workspace, release}, request.signal)
        if (request.signal.aborted) return
        if(summary.workspace!==workspace || summary.release!==release ||
          (summary.publication&&ruleVersion!==undefined&&summary.publication.rule_version!==ruleVersion)){
          setResult('error')
          return
        }
        setResult(summary)
      } catch (error) {
        if (!request.signal.aborted) setResult(error instanceof ServiceError ? error.code : 'error')
      }
    }
    void load()
    return () => request.abort()
  }, [read, attempt, workspace, release,ruleVersion])
  if (result === 'error') return <>
    <Notice tone="error">概览读取失败</Notice>
    <UiButton onClick={() => setAttempt(value => value + 1)}><RefreshCw />重试</UiButton>
  </>
  if (typeof result==='string') return <Feedback code={result} retry={()=>setAttempt(n=>n+1)}/>
  if (!result || result.workspace !== workspace || result.release !== release) return <Loader size="sm" title="读取概览…" subtitle=""/>
  if(result.publication)return <PublicationStatus scope={context} data={result.publication} refresh={()=>setAttempt(n=>n+1)}/>
  const {target, mounts, pending} = result
  return <div className="workspace-content">
    <div className="workspace-line">
      <ReleaseTitle><small>当前可查发布</small><code>{release}</code></ReleaseTitle>
      <UiButton onClick={() => navigate({page:'review', context})}>
        待审核 · {pending ?? '未知'}<ArrowRight />
      </UiButton>
    </div>
    {target && <div className="workspace-line">
      <Notice tone={target.status === 'failed' ? 'error' : 'info'}>
        目标 {target.id} · {target.status === 'failed' ? '更新失败' : '构建中'}
      </Notice>
      <UiButton onClick={() => navigate({page:'tasks', context, selection:target.id})}>查看任务<ArrowRight /></UiButton>
    </div>}
    <div className="workspace-line">
      <h2>仓库版本</h2>
      <UiButton onClick={() => navigate({page:'repositories', context})}>管理仓库<ArrowRight /></UiButton>
    </div>
    {!mounts.length ? <Notice>暂无提交</Notice> :
      <div className="workspace-table"><table>
        <thead><tr><th>仓库与挂载槽</th><th>提交</th><th>语言覆盖</th><th>定位</th></tr></thead>
        <tbody>{mounts.map(mount => <tr key={mount.slot}>
          <th scope="row">{mount.repository}<small>{mount.slot}</small></th>
          <td><span className="commit-label"><GitCommitHorizontal/><code>{mount.commit}</code></span></td>
          <td>{mount.languages.length ? mount.languages.map(language =>
            <span key={language.name} className="language-label" data-state={language.coverage}>
              {language.name} · {{complete:'完整',partial:'部分',unknown:'未知'}[language.coverage]}
            </span>) : '未知'}</td>
          <td><UiButton aria-label={'定位仓库 ' + mount.slot} onClick={() =>
            navigate({page:'repositories', context, selection:mount.repository})}>查看<ArrowRight /></UiButton></td>
        </tr>)}</tbody>
      </table></div>}
  </div>
}
