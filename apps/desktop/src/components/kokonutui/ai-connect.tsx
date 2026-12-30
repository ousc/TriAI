/**
 * @author: @kokonutui
 * @description: AI Connect
 * @version: 1.1.0
 * @date: 2026-10-31
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Cable, Check, Database, Hexagon, X, Zap } from "lucide-react";
import { AnimatePresence, MotionConfig, motion, useReducedMotion } from "motion/react";
import { type ReactNode, useSyncExternalStore } from "react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/Button";

type Link = "idle" | "waiting" | "linked" | "failed";
const EASE_OUT = [0.23, 1, 0.32, 1] as const;

function watchPreference(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {attributes:true,attributeFilter:["data-reduce-motion"]});
  return () => observer.disconnect();
}

interface Props {
  title?: string;
  release: string;
  state: Link;
  onCheck?: () => void;
  disabled: boolean;
  children: ReactNode;
}

// The two endpoints represent the local MCP handshake. A successful check
// does not establish whether an external editor configured this server.
export default function AIConnect({title,release,state,onCheck,disabled,children}: Props) {
  const system = useReducedMotion();
  const preference = useSyncExternalStore(watchPreference,
    () => document.documentElement.hasAttribute("data-reduce-motion"), () => true);
  const reduced = !!system || preference;
  return (
    <MotionConfig reducedMotion={reduced ? "always" : "user"}>
      <section aria-label={title??"桌面 MCP 自检"} style={{margin:"10px 0 0",padding:"12px 14px"}}
        className="mcp-check flex w-full min-w-0 flex-col gap-2 rounded-2xl border border-solid border-white/10 bg-linear-to-br from-white/[.07] to-[#132443]/40 p-3 text-[13px] shadow-[inset_0_1px_0_#ffffff12] backdrop-blur-xl">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 flex-1 items-center gap-2" style={{flexBasis:205}}>
            <span aria-hidden="true" className="flex shrink-0 items-center" style={{gap:0}}>
              <span className="flex size-7 items-center justify-center rounded-lg bg-amber-200/10 text-amber-200 ring-1 ring-amber-100/20"><Hexagon/></span>
              <Handshake state={state} reduced={reduced}/>
              <span className="flex size-7 items-center justify-center rounded-lg bg-blue-200/10 text-blue-100 ring-1 ring-blue-100/20"><Database/></span>
            </span>
            <strong className="min-w-0 truncate text-[13px] font-medium" title={title??"桌面 MCP · 发布 "+release}>
              {title??<>桌面 MCP<span className="visually-hidden"> · 发布 {release}</span></>}
            </strong>
          </div>
          {onCheck && <Button type="button" className="shrink-0 rounded-full bg-amber-100/10 text-amber-100"
            disabled={disabled || state==="waiting"} onClick={onCheck}>
            <Cable size={16} aria-hidden="true"/>检查连接
          </Button>}
        </div>
        <div role="status" aria-live="polite" aria-atomic="true"
          style={{color:state==="failed"?"var(--danger)":state==="linked"?"var(--positive)":"var(--dim)"}}>
          <motion.div key={state} initial={reduced?false:{opacity:0,y:3}}
            animate={{opacity:1,y:0}} transition={{duration:reduced?0:.19,ease:EASE_OUT}}>
            {children}
          </motion.div>
        </div>
      </section>
    </MotionConfig>
  );
}

function Handshake({ state, reduced }: { state: Link; reduced: boolean }) {
  const waiting = state === "waiting" && !reduced;
  return (
    <span className="relative flex h-8 w-16 items-center justify-center">
      <svg
        aria-hidden="true"
        className="absolute inset-0" style={{width:"100%",height:"100%"}}
        fill="none"
        viewBox="0 0 80 40"
      >
        <motion.line
          animate={{ strokeDashoffset: waiting ? [0, -12] : 0 }}
          stroke={state==="failed"?"var(--danger)":state==="waiting"?"var(--gold)":"#7f90a9"}
          initial={{ strokeDashoffset: 0 }}
          strokeDasharray="3 3"
          strokeLinecap="round"
          strokeWidth="1.5"
          transition={
            waiting
              ? {
                  duration: 0.6,
                  ease: "linear",
                  repeat: Number.POSITIVE_INFINITY,
                }
              : { duration: 0 }
          }
          x1="2"
          x2="78"
          y1="20"
          y2="20"
        />
        <motion.line
          animate={{
            pathLength: state === "linked" ? 1 : 0,
            opacity: state === "linked" ? 1 : 0,
          }}
          stroke="var(--positive)"
          initial={false}
          strokeLinecap="round"
          strokeWidth="1.5"
          transition={{ duration: reduced ? 0 : 0.45, ease: EASE_OUT }}
          x1="2"
          x2="78"
          y1="20"
          y2="20"
        />
      </svg>
      <span
        className={cn(
          "relative flex size-5 items-center justify-center rounded-full ring-1",
          state === "linked"
            ? "bg-[#77dcc3] text-[#082131] ring-[#77dcc3]"
            : state === "failed" ? "bg-[#402535] text-[#ffb6a0] ring-[#ffb6a0]/30"
            : "bg-[#18243a] text-[#ffdb91] ring-white/15"
        )}
      >
        <AnimatePresence initial={false} mode="sync">
          <motion.span
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.5 }}
            initial={reduced ? false : { opacity: 0, scale: 0.5 }}
            key={state} className="absolute flex"
            transition={reduced ? {duration:0} : { type: "spring", stiffness: 500, damping: 28 }}
          >
            {state === "linked" ? (
              <Check size={13} strokeWidth={3} />
            ) : state === "failed" ? <X size={13}/> : <Zap size={12}/>
            }
          </motion.span>
        </AnimatePresence>
      </span>
    </span>
  );
}
