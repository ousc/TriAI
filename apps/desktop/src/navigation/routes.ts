import type { Release } from '../api/contracts'
import { useSyncExternalStore } from 'react'

export const pages = {
  overview: '概览', repositories: '仓库', pulls: '提交请求', knowledge: '知识库', search: '搜索',
  calls: '调用层级', impact: '影响分析', compare: '版本差异', honey: '蜜',
  review: '审核', integrations: '集成', tasks: '任务', settings: '设置',
} as const
type Page = keyof typeof pages
export type Context = Release
export type Route = {
  page: Page
  context?: Context
  selection?: string
}

// No free text, source fragments or credentials in history. Do not serialize a
// service response wholesale: only the three opaque IDs belong in a link.
function valid(value: string) {
  return value.trim() !== '' && !/[\u0000-\u001f\u007f\ufffd]/u.test(value)
}

export function routeHref(route: Route): string {
  const { page, context, selection } = route
  if (!Object.hasOwn(pages, page)) throw new Error('未知页面')
  if (!context) {
    if (selection !== undefined) throw new Error('选择项缺少发布上下文')
    return '#/' + page
  }
  if (!valid(context.workspace) || !valid(context.release) || (selection !== undefined && !valid(selection))) {
    throw new Error('无效的导航标识')
  }
  const params = new URLSearchParams({ workspace: context.workspace, release: context.release })
  if (selection !== undefined) params.set('selection', selection)
  return '#/' + page + '?' + params.toString()
}

export function parseRoute(hash: string): Route | null {
  if (hash === '') return { page: 'overview' }
  const match = /^#\/([a-z]+)(?:\?([^#?]+))?$/.exec(hash)
  if (!match || !Object.hasOwn(pages, match[1])) return null
  const page = match[1] as Page
  if (!match[2]) return { page }
  if (/%(?![0-9a-fA-F]{2})/.test(match[2])) return null
  const params = new URLSearchParams(match[2])
  for (const [key, value] of params) {
    if (!['workspace','release','selection'].includes(key) || params.getAll(key).length !== 1 || !valid(value)) return null
  }
  const workspace = params.get('workspace')
  const release = params.get('release')
  if (!workspace || !release) return null
  const selection = params.get('selection') ?? undefined
  return { page, context: { workspace, release }, selection }
}

export function navigate(route: Route, replace = false) {
  const href = routeHref(route)
  if (location.hash !== href) {
    if (replace) history.replaceState(null, '', href)
    else history.pushState(null, '', href)
    window.dispatchEvent(new Event('triai:navigate'))
  }
}

function subscribe(listener: () => void) {
  const events = ['hashchange', 'popstate', 'triai:navigate']
  events.forEach(name => window.addEventListener(name, listener))
  return () => events.forEach(name => window.removeEventListener(name, listener))
}

export function useRoute() {
  const hash = useSyncExternalStore(subscribe, () => location.hash)
  return parseRoute(hash)
}
