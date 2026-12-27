import { pages, type Route } from '../navigation/routes'
import type { Context } from '../api/contracts'
export type Page = Route['page']
export const pageOrder = Object.keys(pages) as Page[]
export function enabledPages(host:object) {
  return pageOrder.filter(page=>Object.hasOwn(host,page) && Boolean(Reflect.get(host,page)))
}

// The native reader uses symbol IDs for calls/references and change IDs for
// comparisons, impact and review. Other adapters have different selection keys.
const symbols = new Set<Page>(['knowledge','calls'])
const changes = new Set<Page>(['impact','compare','review'])
export function sidebarRoute(route:Route, page:Page, verified?:Context):Route {
  const {context,selection}=route
  const destination={page,context}
  if (!verified || !context || verified.workspace!==context.workspace || verified.release!==context.release
    || !selection || route.page===page) return destination
  if (symbols.has(route.page) && symbols.has(page) && /^(0|[1-9][0-9]{0,127})$/.test(selection))
    return {...destination,selection}
  if (changes.has(route.page) && changes.has(page) && verified.changes.includes(selection))
    return {...destination,selection}
  return destination
}
