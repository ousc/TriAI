import { type Dispatch, type SetStateAction, memo, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { BookOpen, FolderSearch, GitBranch, MessageSquarePlus } from 'lucide-react'
import AIMessageQueue, { type QueuedMessage } from '@/components/kokonutui/ai-message-queue'
import AISuggestions from '@/components/kokonutui/ai-suggestions'
import AIContextMeter from '@/components/kokonutui/ai-context-meter'
import { Button } from '@/preview/ui/button'
import { Attachments, SentFiles } from './Attachments'
import { readAttachments } from './fileContent'
import { ToolActivity } from './ToolActivity'
import AIChat, { type ChatMessage } from '@/components/kokonutui/ai-chat'
import { Body } from '../documents/Body'
import { parse } from '../documents/library'
import type { Session } from '../pulls/client'
import { run } from './engine'
import { beginRequest, PermissionDialog, ProviderPicker, providerName, useProvider, useModelKey, resetTrust, type Provider } from './provider'
import './Chat.css'

type Props = { session?: Session; compact?: boolean; initialPrompt?: string; initialFile?:File }
type QueuedTurn = QueuedMessage & { files?: File[] }
type Message = ChatMessage & {
  files?: File[]
  state?: 'writing' | 'done' | 'stopped' | 'failed'
  error?: string
}

function historyFor(messages: Message[]) {
  // Both the local-model and ACP bridges replay 12 messages, two per completed turn.
  return messages.flatMap((m, i) => {
    if (m.role !== 'assistant' || m.state !== 'done') return []
    return [messages[i - 1], m].map(({ role, text }) => ({ role, text }))
  }).slice(-12)
}

const Reply = memo(function Reply({ message }: { message: Message }) {
  const { text, tools, state, error } = message
  return (
    <div className="ask-answer">
      <ToolActivity tools={tools ?? []} running={state === 'writing'} />
      {text && (state === 'done'
        ? <Body body={text} all={[]} doc={parse({ name: 'reply.md', md: text, digest: '' })} jump={() => {}} />
        : <span className="ask-stream">{text}</span>)}
      {state === 'stopped' && <small role="status">已停止</small>}
      {error && <small role="alert">{error}</small>}
    </div>
  )
})

// A reopened workspace may have the same generation and a new grant.
const grants = new WeakMap<AbortSignal, number>()
let grantId = 0
function grantKey(session?: Session) {
  if (!session) return 0
  if (!grants.has(session.grant)) grants.set(session.grant, ++grantId)
  return grants.get(session.grant)
}
export function Chat(props: Props) {
  const { session } = props
  return <Conversation key={JSON.stringify([grantKey(session), !!props.compact, session?.remote, session?.workspace, session?.generation])} {...props} />
}

// A change of model clears submitted messages and queued work. The unsent
// composer stays with its workspace grant until the user explicitly sends it.
function Conversation(props: Props) {
  const provider = useProvider()
  const modelKey = useModelKey()
  const input = useRef(props.initialPrompt ?? '')
  const [files, setFiles] = useState<File[]>(()=>props.initialFile?[props.initialFile]:[])
  return <Thread provider={provider} key={JSON.stringify([provider, modelKey])}
    input={input} files={files} setFiles={setFiles} {...props} />
}

type ThreadProps = Props & {
  provider: Provider
  input: { current: string }
  files: File[]
  setFiles: Dispatch<SetStateAction<File[]>>
}
function Thread({ session, compact, initialPrompt, provider, input, files, setFiles }: ThreadProps) {
  const [queue, setQueue] = useState<QueuedTurn[]>([])
  const owner = useRef<{ session?: Session; epoch?: number } | null>(null)
  const [messages, setMessages] = useState<Message[]>([])
  const [draft, setDraft] = useState<{ prompt: string }>()
  const active = useRef<AbortController | null>(null)
  const serial = useRef(0)
  const last = messages.at(-1)
  const history = historyFor(messages)
  const suggestions = [
    { label: '检查索引', text: '检查仓库索引并补充状态摘要', icon: <FolderSearch/> },
    { label: '追踪调用链', text: '追踪当前仓库的调用链和索引覆盖情况', icon: <GitBranch/> },
    { label: '核对文档', text: '核对当前仓库的文档与代码引用', icon: <BookOpen/> },
  ]
  useEffect(() => {
    if (compact) return
    const ask = (event: Event) => {
      const prompt = (event as CustomEvent).detail?.prompt
      if (typeof prompt === 'string' && prompt.trim()) setDraft({ prompt })
    }
    window.addEventListener('triai:ask', ask)
    return () => window.removeEventListener('triai:ask', ask)
  }, [compact])

  function clearQueue() {
    owner.current = null
    setQueue([])
  }

  useLayoutEffect(() => {
    const unsubscribe = session?.subscribe(stop)
    return () => {
      unsubscribe?.()
      owner.current = null
      active.current?.abort()
      active.current = null
    }
  }, [session])

  useEffect(() => {
    if (!queue.length) { owner.current = null; return }
    const queued = owner.current
    if (!queued || queued.session !== session || queued.epoch !== session?.epoch() ||
        (session && (session.grant.aborted || session.status() !== 'connected')) ||
        last?.state === 'failed' || last?.state === 'stopped') {
      clearQueue()
      return
    }
    if (last?.state !== 'done' || active.current) return
    const first = queue[0]
    setQueue(items => items.filter(item => item.id !== first.id))
    void send(first.text, first.files)
  }, [queue, last?.state, session])

  function submit(prompt: string) {
    const text = prompt || "查看附件"
    setFiles([])
    if (!active.current && !queue.length) {
      void send(text, files)
      return
    }
    if (!owner.current) owner.current = { session, epoch: session?.epoch() }
    const next = { id: String(++serial.current), text, files }
    setQueue(items => [...items, next])
  }

  function stop() {
    clearQueue()
    const current = active.current
    if (!current) return
    active.current = null
    current.abort()
    setMessages(list => list.map(m => m.state === 'writing' ? { ...m, state: 'stopped' } : m))
  }

  async function send(prompt: string, attachments: File[] = [], previous = messages) {
    if (active.current || !prompt.trim()) return
    if (session && (session.status() !== 'connected' || session.grant.aborted)) {
      clearQueue()
      return
    }
    const controller = new AbortController()
    const finish = beginRequest(provider, controller.signal, !!compact)
    if (!finish) return
    active.current = controller
    const id = String(++serial.current)
    const threadHistory = previous === messages ? history : historyFor(previous)
    setMessages([...previous, { id: 'q' + id, role: 'user', text: prompt, files: attachments,
      bubble: attachments.length ? <><SentFiles files={attachments}/>{prompt}</> : undefined },
      { id, role: 'assistant', text: '', state: 'writing' }])
    function update(change: (m: Message) => Message) {
      if (active.current !== controller) return
      setMessages(list => list.map(m => m.id === id ? change(m) : m))
    }
    try {
      const content = await readAttachments(prompt, attachments, controller.signal)
      controller.signal.throwIfAborted()
      await run({
        readOnly:!!compact, session, ...content, history: threadHistory, historyProvider: provider, signal: controller.signal,
        onText: text => update(m => ({ ...m, text })),
        onTool: tool => update(m => ({ ...m, tools: [...(m.tools ?? []), tool] })),
      })
      update(m => m.text.trim() ? { ...m, state: 'done' } : { ...m, state: 'failed', error: '未收到回复' })
    } catch (error) {
      const label = error instanceof Error ? error.message : ''
      update(m => ({ ...m, state: 'failed', error: label || '请求失败' }))
    } finally {
      finish()
      if (active.current === controller) active.current = null
    }
  }

  return (
    <div className={compact ? 'design-chat ask-thread ask-mini' : 'design-chat ask-thread'}>
      <div className="conversation-actions">
        {!!messages.length && <>
          <AIContextMeter limit={12} segments={[
            { id: 'questions', label: '提问', messages: history.length / 2, color: 'bg-sky-400' },
            { id: 'answers', label: '回复', messages: history.length / 2, color: 'bg-violet-400' },
          ]} />
          <Button variant="ghost" size="icon" title="新对话" aria-label="新对话" onClick={()=>{
            stop()
            input.current = ''
            if (!compact) resetTrust()
            setMessages([])
            setFiles([])
            setDraft({ prompt: '' })
          }}><MessageSquarePlus/></Button>
        </>}
      </div>
      <PermissionDialog active={active} />
      <AIChat
        className={compact ? 'ask-chat ask-compact' : 'ask-chat'}
        messages={messages}
        draft={draft}
        draftRef={input}
        attached={files.length > 0}
        controls={<div className="draft-actions">
          <Attachments files={files} setFiles={setFiles}/>
          <ProviderPicker provider={provider} compact={!!compact}/>
        </div>}
        empty={<AISuggestions greeting={compact ? '询问 ' + providerName(provider) : '今天想了解什么？'}
          suggestions={initialPrompt ? [] : suggestions}
          onSend={prompt => setDraft({ prompt })} />}
        placeholder={last ? '继续追问…' : '询问代码、文档或调用关系…'}
        status={last?.state === 'writing' ? 'streaming' : 'ready'}
        renderReply={message => <Reply message={message} />}
        queue={<AIMessageQueue queue={queue} onClear={clearQueue}
          onRemove={id => setQueue(items => items.filter(item => item.id !== id))}
          onReorder={next => setQueue(items =>
            items.length === next.length && items.every(item => next.includes(item)) ? next : items
          )} />}
        onSend={submit}
        onStop={stop}
        onRetry={id => {
          const question = messages.at(-2)
          if (last?.id === id && question?.role === 'user') void send(question.text, question.files, messages.slice(0, -2))
        }}
      />
    </div>
  )
}
