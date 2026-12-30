import {Button as ControlButton} from '@/components/ui/Button'
"use client";

/**
 * @author: @kokonutui
 * @description: AI Inline Citations — triAI release-bound reader adaptation
 * @version: 1.0.0
 * @date: 2026-10-15
 * @license: MIT
 */

import { ArrowUpRight, Droplet } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import {
  type ComponentProps, useCallback, useEffect, useId, useLayoutEffect, useRef, useState,
} from "react";
import { createPortal } from "react-dom";
import type { Release } from "../../api/contracts";
import { cn } from "../../lib/utils";

interface CitationSource extends Release {
  honey_id: string;
  title: string;
}

type Props = Pick<ComponentProps<"button">,
  "ref" | "aria-current" | "aria-describedby" | "onClickCapture" | "onKeyDown" | "className"
> & {
  source: CitationSource;
  onOpen: (source: CitationSource) => void;
};

const OPEN_DELAY_MS = 120;
const CLOSE_DELAY_MS = 90;
const CARD_WIDTH = 288;
const EASE_OUT = [0.23, 1, 0.32, 1] as const;

// Keep the button itself as the reader's focus target. A release change
// disposes both the chip and its portal, including any pending hover timer.
export default function AICitations(props: Props) {
  const { workspace, release, honey_id } = props.source;
  if (!workspace.trim() || !release.trim() || !honey_id.trim()) return null;
  return <CitationChip key={JSON.stringify([workspace, release, honey_id])} {...props}/>;
}

type DocumentSource = { title:string; location:string; excerpt:string }
export function DocumentCitation({source,onOpen}:{source:DocumentSource;onOpen:()=>void}){
  return <InlineCitation source={source} onOpen={onOpen} className="document-chip"/>
}
function CitationChip({ source, onOpen, ...action }: Props){
  return <InlineCitation {...action} source={source} onOpen={()=>onOpen(source)}/>
}
function InlineCitation({ source, onOpen, className, ...action }: Omit<Props,'source'|'onOpen'> & {source:DocumentSource|CitationSource;onOpen:()=>void}) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const card = useRef<HTMLDivElement>(null);
  const previewId = useId();
  const reduced = useReducedMotion();
  const clear = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
  }, []);
  const hide = useCallback(() => {
    clear();
    setAnchor(null);
  }, [clear]);
  const leave = () => {
    clear();
    timer.current = setTimeout(hide, CLOSE_DELAY_MS);
  };
  useEffect(() => clear, [clear]);

  useLayoutEffect(() => {
    if (!anchor || !card.current) return;
    const panel = card.current;
    const place = () => {
      const rect = anchor.getBoundingClientRect();
      const left = rect.left + (rect.width - panel.offsetWidth) / 2;
      const above = rect.top - panel.offsetHeight - 6;
      const top = above >= 8 ? above : rect.bottom + 6;
      panel.style.left = Math.max(8, Math.min(left, innerWidth - panel.offsetWidth - 8)) + "px";
      panel.style.top = Math.max(8, Math.min(top, innerHeight - panel.offsetHeight - 8)) + "px";
    };
    const dismiss = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.isComposing) hide();
    };
    const outside = (e: Event) => {
      if (e.target instanceof Node && !panel.contains(e.target) && !anchor.contains(e.target)) hide();
    };
    place();
    document.addEventListener("keydown", dismiss);
    document.addEventListener("pointerdown", outside);
    document.addEventListener("scroll", outside, true);
    window.addEventListener("resize", place);
    return () => {
      document.removeEventListener("keydown", dismiss);
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("scroll", outside, true);
      window.removeEventListener("resize", place);
    };
  }, [anchor, hide]);

  // Never fetch source text from hover. The destination checks its own grant.
  const label = "location" in source ? source.location : "查看蜜 " + source.honey_id;
  return <>
    <ControlButton {...action} type="button" data-citation-chip=""
      aria-label={label} aria-details={anchor ? previewId : undefined}
      aria-describedby={action["aria-describedby"] ?? (anchor ? previewId : undefined)}
      className={cn("rounded-full text-primary", className)}
      style={{color:"var(--gold)", background:anchor ? "var(--hover)" : undefined, borderRadius:999}}
      onPointerEnter={event => {
        if (event.pointerType !== "mouse") return;
        clear();
        const chip = event.currentTarget;
        timer.current = setTimeout(() => setAnchor(chip), OPEN_DELAY_MS);
      }}
      onPointerLeave={event => {
        if (event.pointerType === "mouse" && document.activeElement !== event.currentTarget) leave();
      }}
      onFocus={event => { clear(); setAnchor(event.currentTarget); }}
      onBlur={hide}
      onClick={() => { hide(); onOpen(); }}>
      <Droplet aria-hidden="true" fill="currentColor"/>
      {"honey_id" in source && source.honey_id.length > 18 ? "查看蜜" : label}
      <ArrowUpRight aria-hidden="true"/>
    </ControlButton>
    {anchor && createPortal(
      <motion.div ref={card} id={previewId} role="tooltip"
        className="fixed z-50 grid gap-2 overflow-auto rounded-xl p-3 shadow-xl"
        style={{
          ...("location" in source && anchor?.closest('.git-source')?{zIndex:1300}:{}),
          width: CARD_WIDTH, maxWidth:"calc(100vw - 16px)", maxHeight:"calc(100vh - 16px)",
          overflowWrap:"anywhere", background:anchor?.closest(".git-source")?"#fff":"var(--panel)", color:anchor?.closest(".git-source")?"#233045":"var(--ink)",
          border:"1px solid var(--line)",
        }}
        initial={reduced ? false : { opacity: 0, scale: 0.97 }}
        animate={{opacity:1, scale:1}} transition={{duration:reduced ? 0 : 0.14, ease:EASE_OUT}}
        onPointerEnter={clear}
        onPointerLeave={() => { if (document.activeElement !== anchor) leave(); }}>
        <strong>{source.title}</strong>
        {"excerpt" in source ? <><small>{source.location}</small><span>{source.excerpt}</span></> : <><small>工作区 {source.workspace} · 发布 {source.release}</small>
        <code style={{color:"var(--gold)"}}>{source.honey_id}</code></>}
      </motion.div>, document.body)}
  </>;
}
