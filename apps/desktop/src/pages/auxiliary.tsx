import type { ReactNode } from 'react'
import type { Release } from '../api/contracts'
import type { Route } from '../navigation/routes'
import { HoneyPage, type HoneyHost } from './honey/HoneyPage'
import { ReviewPage, type ReviewHost } from './review/ReviewPage'
import { IntegrationsPage, type IntegrationHost } from './integrations/IntegrationsPage'
import { TasksPage, type TasksHost } from './tasks/TasksPage'
import { SettingsPage, type SettingsHost } from './settings/SettingsPage'
import './auxiliary.css'

export type AuxiliaryHost = {
  grant?:AbortSignal
  honey?:HoneyHost
  review?:ReviewHost
  integrations?:IntegrationHost
  tasks?:TasksHost
  settings?:SettingsHost
}
export function auxiliaryPage(host:AuxiliaryHost,route:Route & {context:Release}):ReactNode {
  const {context,page,selection}=route
  const key=JSON.stringify([context.workspace,context.release,page,selection])
  if (page==='honey' && host.honey) return <HoneyPage key={key} context={context} host={host.honey} subject={selection?{honey_id:selection}:undefined}/>
  if (page==='review' && host.review) return <ReviewPage key={key} context={context} host={host.review} selection={selection}/>
  if (page==='integrations' && host.integrations) return <IntegrationsPage key={key} context={context} host={host.integrations}/>
  if (page==='tasks' && host.tasks) return <TasksPage key={key} context={context} host={host.tasks} selection={selection}/>
  if (page==='settings' && host.settings) return <SettingsPage key={key} context={context} host={host.settings}/>
  return null
}
