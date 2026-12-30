import { useEffect, useMemo, useRef, useState } from 'react'
import * as Popover from '@radix-ui/react-popover'
import { Command } from 'cmdk'
import { Link2, Undo2, ChevronLeft } from 'lucide-react'
import { Button } from '../../components/ui/Button'
import { Input } from '../../components/ui/Fields'
import { Select } from '../../components/ui/Select'
import { DocumentCitation } from '../../components/kokonutui/ai-citations'
import { parse, type FileEntry } from './library'
import {
  anchor,
  verify,
  links,
  position,
  isMarkdown,
  extract,
  type Load,
  type ManualLink,
  type Span,
} from './linkStore'

type Range = { start: number; end: number }
type Props = {
  onLinks?:(rows:ManualLink[])=>void
  cite: { current: ((range: Range & { from: number; to: number }) => void) | null }
  file: FileEntry
  focus: Range
  scope: string
  paths: string[]
  load: Load
  visit: (s: Span) => void
}
function RangeChoice({
  file,
  value,
  change,
  label,
}: {
  file: FileEntry
  value: Range
  change: (v: Range) => void
  label: string
}) {
  const parts = useMemo(() => (isMarkdown(file.name) ? parse(file).parts : []), [file])
  const matched = parts.find((p) => p.line === value.start && p.end === value.end)
  let excerpt = ''
  try {
    excerpt = extract(file, value.start, value.end).slice(0, 155)
  } catch {
    /* Numeric input may be in progress. */
  }
  return (
    <div className="link-range">
      <strong title={file.name}>
        {label} · {file.name}
      </strong>
      {parts.length > 0 && (
        <Select
          aria-label={label + '章节'}
          value={matched?.id ?? ''}
          onValueChange={(id) => {
            const selected = parts.find((p) => p.id === id)
            if (selected) change({ start: selected.line, end: selected.end })
          }}
        >
          <Select.Option value="" disabled>
            自定义行号
          </Select.Option>
          {parts.map((p) => (
            <Select.Option value={p.id} key={p.id}>
              {'L' + p.line + ' · ' + p.title}
            </Select.Option>
          ))}
        </Select>
      )}
      <div className="docbar">
        <span>行</span>
        <Input
          inputMode="numeric"
          aria-label={label + '起始行'}
          value={value.start || ''}
          onChange={(e) => {
            if (/^\d*$/.test(e.target.value)) change({ ...value, start: Number(e.target.value) })
          }}
        />
        <span>–</span>
        <Input
          inputMode="numeric"
          aria-label={label + '结束行'}
          value={value.end || ''}
          onChange={(e) => {
            if (/^\d*$/.test(e.target.value)) change({ ...value, end: Number(e.target.value) })
          }}
        />
      </div>
      <small>{excerpt || '请选择有效行号'}</small>
    </div>
  )
}
export function ManualLinks({ onLinks, cite, file, focus, scope, paths, load, visit }: Props) {
  const [rows, setRows] = useState<ManualLink[]>([])
  const [open, pop] = useState(false),
    [kind, choose] = useState<ManualLink['kind']>('引用')
  const [target, setTarget] = useState<FileEntry>()
  const [from, setFrom] = useState(focus),
    [to, setTo] = useState({ start: 1, end: 1 })
  const [query, filter] = useState(''),
    [count, more] = useState(80)
  const [busy, setBusy] = useState(false),
    [warning, warn] = useState('')
  const [selection, setSelection] = useState<{ from: number; to: number }>()
  const excerpt = selection ? file.md.slice(selection.from, selection.to) : ''
  useEffect(() => {
    cite.current = (range) => {
      if (busy) return
      const text = file.md.slice(range.from, range.to)
      if (!text.trim()) return
      setFrom({ start: range.start, end: range.end })
      choose('引用')
      setSelection({ from: range.from, to: range.to })
      warn('')
      filter('')
      more(80)
      setTarget(undefined)
      pop(true)
    }
    return () => {
      cite.current = null
    }
  }, [cite, file, busy])
  const life = useRef<AbortController | null>(null)
  const matches = useMemo(
    () => paths.filter((p) => p.toLowerCase().includes(query.trim().toLowerCase())),
    [paths, query],
  )
  useEffect(() => {
    const controller = new AbortController()
    life.current = controller
    let revision = 0
    function refresh(event?: Event) {
      if (event && (event as CustomEvent<string>).detail !== scope) return
      const ticket = ++revision
      void links(scope, undefined, controller.signal)
        .then(rows => { if (!controller.signal.aborted && ticket === revision) {setRows(rows);onLinks?.(rows)} })
        .catch(() => {
          if (!controller.signal.aborted && ticket === revision) warn('关联读取失败')
        })
    }
    refresh()
    window.addEventListener('triai:source-links', refresh)
    return () => {
      controller.abort()
      window.removeEventListener('triai:source-links', refresh)
    }
  }, [scope,onLinks])
  async function run(task: (signal: AbortSignal) => Promise<void>, message: string) {
    const signal = life.current?.signal
    if (!signal || signal.aborted || busy) return
    setBusy(true)
    warn('')
    try {
      await task(signal)
    } catch {
      if (!signal.aborted) warn(message)
    } finally {
      if (!signal.aborted) setBusy(false)
    }
  }
  function pick(path: string) {
    void run(async (signal) => {
      const dest = await load(path)
      signal.throwIfAborted()
      const part = isMarkdown(path) && parse(dest).parts[0]
      setTo(part ? { start: part.line, end: part.end } : { start: 1, end: 1 })
      setTarget(dest)
    }, '无法读取目标文件')
  }
  function save() {
    if (!target) return
    void run(async (signal) => {
      const [a, b] = await Promise.all([anchor(file, from.start, from.end), anchor(target, to.start, to.end)])
      if (JSON.stringify(a) === JSON.stringify(b)) {
        warn('请选择不同片段')
        return
      }
      signal.throwIfAborted()
      await verify(load, a)
      signal.throwIfAborted()
      await verify(load, b)
      signal.throwIfAborted()
      const row: ManualLink = {
        scope,
        id: JSON.stringify([kind, a, b]),
        origin: 'manual',
        kind,
        from: a,
        to: b,
        created: Date.now(),
      }
      // Keep the shared line-range key so Skill-created links and GUI
      // links remain interoperable. Offsets index the same SHA-bound UTF-16 text.
      const previous = rows.find((r) => r.id === row.id)?.selections ?? []
      if (selection || previous.length)
        row.selections = selection
          ? [...previous.filter((x) => x.from !== selection.from || x.to !== selection.to), selection]
          : previous
      setRows(await links(scope, row, signal))
      pop(false)
    }, '保存失败，请核对片段和行号')
  }
  const visible = rows.filter((r) => r.from.path === file.name || r.to.path === file.name)
  return (
    <>
      <div className="docbar human-links">
        <Popover.Root
          open={open}
          onOpenChange={(value) => {
            if (busy) return
            pop(value)
            warn('')
            if (value) {
              setTarget(undefined)
              setFrom(focus)
              setSelection(undefined)
              filter('')
              more(80)
            }
          }}
        >
          <Popover.Trigger asChild>
            <Button>
              <Link2 />
              添加关联
            </Button>
          </Popover.Trigger>
          <Popover.Content
            align="start"
            sideOffset={6}
            className="pickerDoc link-editor"
            aria-label="手动关联"
          >
            <Select
              aria-label="关系"
              value={kind}
              onValueChange={(v) => choose(v === '引用' ? '引用' : '关联')}
            >
              <Select.Option value="引用">引用</Select.Option>
              <Select.Option value="关联">关联</Select.Option>
            </Select>
            {excerpt && <blockquote className="selected-excerpt">{excerpt}</blockquote>}
            <RangeChoice
              label="来源"
              file={file}
              value={from}
              change={(v) => {
                setSelection(undefined)
                setFrom(v)
              }}
            />
            {target ? (
              <>
                <Button disabled={busy} onClick={() => setTarget(undefined)}>
                  <ChevronLeft />
                  更换文件
                </Button>
                <RangeChoice label="目标" file={target} value={to} change={setTo} />
              </>
            ) : (
              <Command shouldFilter={false} label="目标文件">
                <Command.Input
                  placeholder="搜索仓库文件"
                  value={query}
                  onValueChange={(s) => {
                    filter(s)
                    more(80)
                  }}
                />
                <Command.List>
                  <Command.Empty>没有匹配文件</Command.Empty>
                  {matches.slice(0, count).map((path) => (
                    <Command.Item
                      key={path}
                      value={JSON.stringify(path)}
                      disabled={busy}
                      onSelect={() => pick(path)}
                    >
                      {path}
                    </Command.Item>
                  ))}
                  {matches.length > count && (
                    <Command.Item value="more" onSelect={() => more(count + 80)}>
                      更多文件
                    </Command.Item>
                  )}
                </Command.List>
              </Command>
            )}
            {warning && <span role="alert">{warning}</span>}
            <div className="docbar">
              <Button disabled={busy} onClick={() => pop(false)}>
                取消
              </Button>
              <Button disabled={!target || busy} onClick={save}>
                {busy ? '核对中…' : '保存' + kind}
              </Button>
            </div>
          </Popover.Content>
        </Popover.Root>
        {!open && warning && <span role="alert">{warning}</span>}
        <div className="human-trail">
          {visible.map((row) => {
            const forward =
              row.from.path === file.name &&
              !(row.to.path === file.name && row.to.start === focus.start && row.to.end === focus.end)
            const [here, there] = forward ? [row.from, row.to] : [row.to, row.from]
            return (
              <span key={row.id} className="human-edge">
                <span
                  title={
                    forward && row.from.digest === file.digest && Array.isArray(row.selections)
                      ? row.selections.map((x) => file.md.slice(x.from, x.to)).join(' · ')
                      : undefined
                  }
                >
                  {row.origin === 'agent' ? 'Agent · ' : '人工 · '}{forward ? row.kind : row.kind === '引用' ? '被引用' : '关联'} · L{here.start}–
                  {here.end}
                </span>
                <DocumentCitation
                  source={{
                    title: there.path,
                    location: position(there),
                    excerpt: 'SHA-256 · ' + there.digest,
                  }}
                  onOpen={() =>
                    void run(async (signal) => {
                      await verify(load, here)
                      signal.throwIfAborted()
                      await verify(load, there)
                      signal.throwIfAborted()
                      visit(there)
                    }, '关联需复核')
                  }
                />
                <Button
                  aria-label={'撤销' + row.kind + ' ' + position(there)}
                  title="撤销"
                  disabled={busy}
                  onClick={() =>
                    void run(async (signal) => setRows(await links(scope, row.id, signal)), '撤销失败')
                  }
                >
                  <Undo2 />
                </Button>
              </span>
            )
          })}
        </div>
      </div>
    </>
  )
}
