"use client";

/**
 * @author: @kokonutui
 * @description: AI Tool Approval
 * @version: 1.0.0
 * @date: 2026-10-15
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Clock3, LockKeyhole, ShieldCheck, X } from "lucide-react"
import { MotionConfig, motion, useReducedMotion } from "motion/react"
import { type ReactNode, useId, useRef, useSyncExternalStore } from "react"
import { Button } from "../ui/Button"
import { Modal } from "../ui/Modal"
import "./ai-tool-approval.css"

type ToolCallState = "approval-requested" | "approval-responded"
interface ToolCall {
  id: string
  workspace: string
  busy: boolean
  failed?: boolean
}
interface ApprovalBridge {
  subscribe(listener: () => void): () => void
  read(): ToolCall | null
  dismiss(): void
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const

function StatusIcon({ state }: { state: ToolCallState }) {
  if (state === "approval-responded") {
    return (
      <svg
        aria-hidden="true"
        className="size-3.5 motion-safe:animate-spin"
        fill="none"
        style={{ animationDuration: "0.8s" }}
        viewBox="0 0 16 16"
      >
        <circle
          className="stroke-zinc-200 dark:stroke-zinc-700"
          cx="8"
          cy="8"
          r="6.25"
          strokeWidth="1.5"
        />
        <path
          className="stroke-zinc-700 dark:stroke-zinc-200"
          d="M8 1.75a6.25 6.25 0 0 1 6.25 6.25"
          strokeLinecap="round"
          strokeWidth="1.5"
        />
      </svg>
    );
  }
  return <ShieldCheck aria-hidden="true"/>
}

function ToolInput({workspace}: {workspace:string}) {
  return (
    <dl className="query-target">
      <dt>本机服务</dt>
      <dd>TriAI</dd>
      <dt>工作区</dt>
      <dd><bdi>{workspace}</bdi></dd>
    </dl>
  )
}

export function ApprovalFrame({id,title,busy=false,close,children,once=false}:{
  id:string;title:string;busy?:boolean;close:()=>void;once?:boolean;
  children:(fallback:React.RefObject<HTMLButtonElement|null>)=>ReactNode
}){
  const titleId=useId()
  const fallback=useRef<HTMLButtonElement>(null)
  const reduced=useReducedMotion()||document.documentElement.hasAttribute("data-reduce-motion")
  return (
    <Modal title={title} initialFocus={fallback} close={close} dismissOutside={once} className={once?"query-approval ask-permission":"query-approval"}>
      <MotionConfig reducedMotion="user">
        <motion.div
          animate={{opacity:1,y:0,filter:"blur(0px)"}}
          initial={reduced?false:{opacity:0,y:8,filter:"blur(2px)"}}
          transition={{duration:reduced?0:0.22,ease:EASE_OUT}}
        >
          <section data-call-id={id} aria-labelledby={titleId} aria-busy={busy}>
            <div className="query-title">
              <StatusIcon state={busy?"approval-responded":"approval-requested"}/>
              <h2 id={titleId}>{title}</h2>
              <Button type="button" aria-label={once?"关闭并拒绝":"关闭并仅本次隔离"} disabled={busy} onClick={close}><X aria-hidden/></Button>
            </div>
            {children(fallback)}
          </section>
        </motion.div>
      </MotionConfig>
    </Modal>
  )
}

function ApprovalCard({call,close}: {call:ToolCall;close:()=>void}) {
  return <ApprovalFrame id={call.id} title="工作区查询授权" busy={call.busy} close={close}>
    {fallback=><>
            <ToolInput workspace={call.workspace}/>
            <p>为此工作区记住查询方式</p>
            <div className="query-actions">
              <Button type="button" data-query-choice="isolated" disabled={call.busy}>
                <LockKeyhole aria-hidden/>使用隔离模式
              </Button>
              <Button type="button" data-query-choice="local" className="primary" disabled={call.busy}>
                <ShieldCheck aria-hidden/>允许本地查询
              </Button>
            </div>
            <Button type="button" ref={fallback} data-query-choice="once" disabled={call.busy}>
              <Clock3 aria-hidden/>仅本次隔离
            </Button>
            {call.failed&&<p role="alert">授权未确认，请重试</p>}
    </>}
  </ApprovalFrame>
}

const skip=()=>()=>{}
const empty=()=>null
export default function QueryApproval(){
  const bridge=(window as Window & {triAIApproval?:ApprovalBridge}).triAIApproval
  const call=useSyncExternalStore(bridge?.subscribe??skip,bridge?.read??empty)
  return bridge&&call?<ApprovalCard key={call.id} call={call} close={bridge.dismiss}/>:null
}
