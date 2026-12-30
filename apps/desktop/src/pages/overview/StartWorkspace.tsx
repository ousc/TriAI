import {nativePullActions,type PullActions} from '../repositories/pullImport'
import {type ReactNode,useMemo,useState} from 'react'
import {PreviewShell} from '../../ui/layout/PreviewShell'
import {useViews,destination} from '../../ui/layout/WorkspaceViews'
import {useUnread} from '../tasks/Inbox'
import {Chat} from '../assistant/Chat'
import {Requests} from '../pulls/Requests'
import {IndexActivity} from '../tasks/IndexActivity'
import {ClientTemplates} from '../integrations/IntegrationsPage'
import {StartupSettings} from '../settings/NativeSettings'
import {Setup,type SetupActivity} from '../repositories/Setup'
import type {Management} from '../../api/repositoryManagement'
import {ScheduleHost} from '../repositories/CatalogSchedule'
import {CatalogContext} from '../repositories/PublishedCatalog'
import {extensionPicker,type SetupPicker} from '../../api/setup'
import {WorkspaceHome} from './WorkspaceHome'

type BrowserViews={
 pulls?:PullActions
 activity?:SetupActivity
 counts?:number[]
 names:string[]
 add:()=>void
 render:(views:ReturnType<typeof useViews>)=>ReactNode
}
export function StartWorkspace({picker,extra,management,browser}:{browser?:BrowserViews;picker:SetupPicker;extra?:SetupPicker;management?:Management}){
 const v=useViews(browser?'repositories':'chat',undefined,picker,browser)
 const unread=useUnread()
 const page=destination(v.current)
 const extension=useMemo(()=>browser?undefined:extra??(picker.publishedOnly?extensionPicker():undefined),[extra,picker,!!browser])
 const [primary,update]=useState<SetupActivity>({text:picker.issue?'配置异常':'',running:false})
 const [addition,updateAddition]=useState<SetupActivity>()
 // A hidden import form may finish restoring while the reader is opening.
 const activity=extension&&addition?.text&&!primary.running&&!primary.error?addition:primary
 return <main className="workspace-shell startup-workspace" data-glass="true" aria-label="工作区" data-agent={v.current} data-browser={browser?true:undefined}>
   <PreviewShell browser={!!browser} current={v.current} onNavigate={v.go} counts={browser?(browser.counts as [number,number,number,number]??[0,0,browser.names.length,browser.names.length]):v.counts} unread={unread}
    onSearch={v.openSearch} onAdd={browser?.add??(picker.publishedOnly&&!extension?undefined:v.openAdd)}/>
   <ScheduleHost.Provider value={management}>
   <CatalogContext.Provider value={v.catalog}>
   <section>
     <div className="dialoguePage" hidden={v.current!=='chat'}><Chat/></div>
     {v.current==='notifications'&&v.inbox}
     {!browser&&(v.current==='overview'||v.current==='stats')&&<WorkspaceHome {...v.dashboard} picker={picker} setup={activity}
       openRepos={()=>v.go('repositories')} openAgents={()=>v.go('integrations')}/>}
     {browser?browser.render(v):<div hidden={page!=='repositories'} className="workspace-setup">
       <Setup picker={picker} onActivity={update} addRequest={extension?0:v.addRequest}/>
     </div>}
     {extension&&<div hidden><Setup extension picker={extension} onActivity={updateAddition} addRequest={v.addRequest}/></div>}
     {page==='pulls'&&<Requests {...(browser?browser.pulls:nativePullActions(extension??picker,!!extension))}/>}
     {page==='integrations'&&<ClientTemplates workspaceUI/>}
     {page==='settings'&&<StartupSettings browser={!!browser} openAgents={()=>v.go('integrations')} openRepos={()=>v.go('repositories')}/>}
   </section>
   </CatalogContext.Provider>
   </ScheduleHost.Provider>
   <IndexActivity activity={browser?.activity??activity}/>
   {v.menu}
 </main>
}
