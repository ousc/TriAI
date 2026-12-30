import { useEffect, useRef, useState } from 'react'
import { Modal } from '../../components/ui/Modal'
import { Button } from '../../components/ui/Button'
import { Checkbox, Input, Textarea } from '../../components/ui/Fields'
import { Select } from '../../components/ui/Select'
import { api, errorLabel } from './client'
import catalog from '../../../src-tauri/src/setup/pulls/catalog.json'
type Field = { required?: boolean; type?: string; default?: unknown; description?: string; enum?: unknown[] }
type Definition = {
  key: string
  group: string
  title: string
  method: string
  path: string
  params?: Record<string, Field>
  query?: Record<string, Field>
  body?: { type?: string; description?: string; properties?: Record<string, Field>; required?: string[] }
  body_required?: boolean
  content_type?: string
}
const defs = catalog as Definition[]
const groups = ['params', 'query'] as const
const secret = /token|secret|password|private_key|authorization|cookie|credential|^code$|^key$|access_key/i
function present(data: unknown) {
  let hidden = false
  const text = JSON.stringify(
    data,
    (key, value) => {
      if (secret.test(key) && value != null) {
        hidden = true
        return '•••'
      }
      return value
    },
    2,
  )
  return { text, original: hidden ? JSON.stringify(data, null, 2) : '' }
}
function Request({ d }: { d: Definition }) {
  const fields = Object.entries(d.body?.properties || {}).filter(([name]) => name !== 'file')
  const upload = d.content_type === 'multipart/form-data'
  const oauth = d.key === 'auth oauth'
  const [atomgit, host] = useState(false)
  const [atomgitToken, credential] = useState('')
  const [anonymous, guest] = useState(false)
  const [save, output] = useState(
    oauth || ['run download', 'run download-log', 'release download', 'repo raw'].includes(d.key),
  )
  const [values, set] = useState<Record<string, string>>({})
  const [body, write] = useState(() => {
    if (!d.body || d.body.type === 'array' || (!d.body_required && !upload)) return ''
    return JSON.stringify(
      Object.fromEntries(
        fields
          .filter(([k]) => d.body?.required?.includes(k))
          .map(([k, v]) => [k, v.default ?? (v.type === 'string' ? '' : null)]),
      ),
      null,
      2,
    )
  })
  const [result, show] = useState({ text: '', original: '' }),
    [revealed, reveal] = useState(false),
    [busy, wait] = useState(false),
    [review, confirm] = useState(false)
  function clear() {
    confirm(false)
    show({ text: '', original: '' })
    reveal(false)
  }
  function inputs(group: (typeof groups)[number]) {
    return Object.entries(d[group] || {})
      .filter(
        ([key]) =>
          !oauth ||
          !['code', 'refresh_token'].includes(key) ||
          values.querygrant_type === (key === 'code' ? 'authorization_code' : 'refresh_token'),
      )
      .map(([key, field]) => {
        const id = group + key
        const value = values[id] || ''
        const required =
          field.required ||
          group === 'params' ||
          (oauth && key === 'client_id' && values.querygrant_type === 'authorization_code') ||
          (oauth && ['code', 'refresh_token'].includes(key))
        const options = field.enum?.map(String) ?? (field.type === 'boolean' ? ['true', 'false'] : [])
        return { id, key, field, value, required, options }
      })
  }
  function args(group: (typeof groups)[number]) {
    return Object.fromEntries(
      inputs(group)
        .filter((x) => x.value.trim())
        .map(({ key, field, value }) => [
          key,
          field.type === 'array' ? value.split(',').map((x) => x.trim()) : value.trim(),
        ]),
    )
  }
  const valid =
    (!atomgit || anonymous || !!atomgitToken.trim()) &&
    groups.every((g) => inputs(g).every(({ required, value }) => !required || !!value.trim()))
  async function run() {
    if (busy || !valid) return
    wait(true)
    reveal(false)
    show({ text: '', original: '' })
    try {
      for (const g of groups) {
        for (const { key, value, field } of inputs(g)) {
          if (!value.trim()) continue
          if (field.type === 'integer' && !/^-?\d+$/.test(value.trim())) throw new Error(key + ' 需要整数')
          if (field.type === 'number' && !Number.isFinite(Number(value))) throw new Error(key + ' 需要数字')
        }
      }
      const parsed: unknown =
        d.body && body.trim()
          ? JSON.parse(body, (_key, value: unknown) => {
              if (
                typeof value === 'number' &&
                (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))
              )
                throw new Error('JSON 数值超出安全范围')
              return value
            })
          : null
      if (d.body && (d.body_required || parsed !== null || upload)) {
        if (d.body.type === 'array') {
          if (!Array.isArray(parsed)) throw new Error('请输入 JSON 数组')
        } else {
          if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
            throw new Error('请输入 JSON 对象')
          for (const key of d.body.required || []) {
            if (upload && key === 'file') continue
            const value = (parsed as Record<string, unknown>)[key]
            if (value == null || value === '') throw new Error('请填写 ' + key)
          }
        }
      }
      const data = {
        key: d.key,
        atomgit,
        anonymous,
        save,
        atomgitToken: atomgit && !anonymous ? atomgitToken.trim() : undefined,
        params: args('params'),
        query: args('query'),
        body: parsed,
      }
      if (d.method !== 'GET' && !review) {
        confirm(true)
        show(present({ params: data.params, query: data.query, body: data.body }))
        return
      }
      confirm(false)
      const response = await api<{ status: string; result?: unknown; saved?: boolean; bytes?: number }>(
        'gitcode',
        'api',
        data,
      )
      if (oauth) set({})
      show(response.saved ? { text: '已保存 · ' + response.bytes + ' B', original: '' } : present(response))
    } catch (e) {
      confirm(false)
      show({
        text:
          e instanceof SyntaxError
            ? 'JSON 格式错误'
            : e instanceof Error
              ? e.message
              : e === 'EXISTS'
                ? '文件已存在，请选择新文件名'
                : errorLabel(e),
        original: '',
      })
    } finally {
      wait(false)
    }
  }
  return (
    <div className="api-form">
      <strong>{d.title}</strong>
      <code>
        {d.method} {d.path}
      </code>
      {!oauth && (
        <>
          <Select
            aria-label="服务地址"
            disabled={busy}
            value={atomgit ? 'atomgit' : 'gitcode'}
            onValueChange={(v) => {
              clear()
              credential('')
              host(v === 'atomgit')
            }}
          >
            <Select.Option value="gitcode">api.gitcode.com</Select.Option>
            <Select.Option value="atomgit">api.atomgit.com</Select.Option>
          </Select>
          {d.method === 'GET' && (
            <label>
              <Checkbox
                checked={anonymous}
                disabled={busy}
                onCheckedChange={(v) => {
                  clear()
                  guest(v)
                  credential('')
                }}
              />
              匿名查询
            </label>
          )}
          {atomgit && !anonymous && (
            <Input
              aria-label="AtomGit Token"
              type="password"
              autoComplete="off"
              placeholder="AtomGit Token"
              value={atomgitToken}
              disabled={busy}
              onChange={(e) => {
                clear()
                credential(e.target.value)
              }}
            />
          )}
        </>
      )}
      {groups.map((g) =>
        inputs(g).map(({ id, key, field, value, required, options }) => {
          const change = (next: string) => {
            clear()
            set({
              ...values,
              [id]: next,
              ...(oauth && key === 'grant_type' ? { querycode: '', queryrefresh_token: '' } : {}),
            })
          }
          return (
            <label key={id} title={field.description}>
              {key}
              {required ? ' *' : ''}
              {options.length ? (
                <Select aria-label={key} disabled={busy} value={value} onValueChange={change}>
                  <Select.Option value="">{required ? '请选择' : '默认'}</Select.Option>
                  {options.map((x) => (
                    <Select.Option key={x} value={x}>
                      {x}
                    </Select.Option>
                  ))}
                </Select>
              ) : (
                <Input
                  disabled={busy}
                  type={secret.test(key) ? 'password' : 'text'}
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={field.type === 'array' ? '逗号分隔' : field.description || field.type}
                  value={value}
                  onChange={(e) => change(e.target.value)}
                />
              )}
            </label>
          )
        }),
      )}
      {d.body && (!upload || fields.length > 0) && (
        <>
          <small>
            {d.body.description ||
              fields.map(([k]) => k + (d.body?.required?.includes(k) ? ' *' : '')).join(' · ')}
          </small>
          <Textarea
            disabled={busy}
            aria-label="JSON 请求体"
            placeholder={d.body.type === 'array' ? 'JSON 数组' : 'JSON 对象'}
            spellCheck={false}
            value={body}
            onChange={(e) => {
              clear()
              write(e.target.value)
            }}
          />
        </>
      )}
      {!oauth && (
        <label>
          <Checkbox
            checked={save}
            disabled={busy}
            onCheckedChange={(v) => {
              clear()
              output(v)
            }}
          />
          保存到新文件
        </label>
      )}
      <Button disabled={busy || !valid} onClick={run}>
        {busy
          ? '请求中…'
          : d.method === 'GET'
            ? save
              ? '下载'
              : '查询'
            : review
              ? upload
                ? '选择上传文件'
                : oauth
                  ? '保存 OAuth 凭据'
                  : '确认提交'
              : '预览请求'}
      </Button>
      {result.original && (
        <Button onClick={() => reveal(!revealed)}>{revealed ? '隐藏敏感字段' : '显示敏感字段'}</Button>
      )}
      {result.text && <pre aria-label="请求结果">{revealed ? result.original : result.text}</pre>}
    </div>
  )
}
export default function Catalog({ close, initialKey }: { close: () => void; initialKey?: string }) {
  const [q, filter] = useState(''),
    [d, choose] = useState(defs.find((x) => x.key === (initialKey ?? 'auth prs')) ?? defs[0]!),
    [group, setGroup] = useState('')
  const active = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    if (initialKey) active.current?.scrollIntoView?.({ block: 'nearest' })
  }, [initialKey])
  const words = q.trim().toLowerCase().split(/\s+/)
  const matches = defs.filter(
    (x) =>
      (!group || x.group === group) &&
      words.every((word) =>
        [x.group, x.title, x.key, x.method, x.path].join(' ').toLowerCase().includes(word),
      ),
  )
  return (
    <Modal title="Power AtomGit" className="pr-catalog" close={close}>
      <div className="pr-bar">
        <strong>Power AtomGit</strong>
        <span>{matches.length}</span>
        <Select aria-label="接口分类" value={group} onValueChange={setGroup}>
          <Select.Option value="">全部分类</Select.Option>
          {Array.from(new Set(defs.map((x) => x.group))).map((x) => (
            <Select.Option key={x} value={x}>
              {x}
            </Select.Option>
          ))}
        </Select>
        <Button onClick={close}>关闭</Button>
      </div>
      <div className="pr-columns">
        <div>
          <Input
            aria-label="搜索 API"
            placeholder="搜索 API"
            value={q}
            onChange={(e) => filter(e.target.value)}
          />
          {!matches.length && <span role="status">无匹配接口</span>}
          {matches.map((x) => (
            <Button
              ref={x.key === d.key ? active : undefined}
              key={x.key}
              aria-pressed={x.key === d.key}
              onClick={() => choose(x)}
            >
              <small>{x.method}</small>
              {x.title}
            </Button>
          ))}
        </div>
        <Request key={d.key} d={d} />
      </div>
    </Modal>
  )
}
