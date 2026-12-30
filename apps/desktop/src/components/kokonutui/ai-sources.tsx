import {Button as ControlButton} from '@/components/ui/Button'
"use client";

/**
 * AI Sources · Kokonut UI 1.0.0 · MIT (see LICENSE)
 * Desktop adaptation: source IDs belong to a pinned explanation. No URL,
 * network lookup or deferred unmount of an authorized excerpt.
 */
import { ArrowUpRight, ChevronDown, FileCode2, FileText, Activity, Hexagon } from "lucide-react";
import { MotionConfig, motion } from "motion/react";
import { type ComponentProps, type CSSProperties, type ReactNode, useId, useRef, useState } from "react";
import {useVirtualizer} from "@tanstack/react-virtual";
import { cn } from "@/lib/utils";

const icons = { code: FileCode2, document: FileText, runtime: Activity, record: Hexagon };
const STACKED = 3;

export interface Source {
  id: string;
  kind: keyof typeof icons;
  title: string;
  content?: ReactNode;
  initial?: string;
}

export interface AISourcesProps {
  sources: readonly Source[];
  /** A single call has no intermediate folder between its result and its disclosure. */
  label?: string;
  onCollapse?: () => void;
  defaultOpen?: boolean;
  total?: number;
  offset?: number;
  virtualRowHeight?: number;
  activeId?: string;
}

function Mark({ kind, initial }: Pick<Source, "kind" | "initial">) {
  const Icon = Object.hasOwn(icons, kind) ? icons[kind] : icons.record;
  return (
    <span aria-hidden="true" className="inline-flex size-6 shrink-0 items-center justify-center rounded-full bg-[var(--night)] text-[var(--gold)] ring-1 ring-[var(--line)]">
      {initial || <Icon />}
    </span>
  );
}

export function SourceToggle({ className, ...props }: Omit<ComponentProps<"button">, "children">) {
  return (
    <ControlButton {...props} type="button" className={cn("group/source", className)}>
      <ArrowUpRight aria-hidden="true" className="text-[var(--gold)] transition-transform group-hover/source:translate-x-0.5 group-focus-visible/source:translate-x-0.5 motion-reduce:transition-none" />
      {props["aria-expanded"] ? "收起原文" : "查看原文"}
    </ControlButton>
  );
}

function Row({ source, index, style, active, size }: { source: Source; index: number; style?: CSSProperties; active?:boolean; size?:number }) {
  return (
    <li style={style} aria-setsize={size} aria-posinset={size?index+1:undefined} aria-current={active?"location":undefined} className="aux-card list-none transition-colors hover:border-[var(--dim)] focus-within:border-[var(--gold)]">
      <div className="flex min-w-0 items-center gap-2">
        <Mark kind={source.kind} initial={source.initial} />
        <p className="min-w-0 flex-1">{source.title}</p>
        <small aria-hidden="true" className="tabular-nums">{index + 1}</small>
      </div>
      {source.content}
    </li>
  );
}

function VirtualSources({sources,listId,label,height,activeId,offset,total}:AISourcesProps & {height:number;listId:string;offset:number}){
  const ref=useRef<HTMLOListElement>(null)
  const virtual=useVirtualizer({
    count:sources.length,getScrollElement:()=>ref.current,estimateSize:()=>height,
    getItemKey:index=>sources[index].id,overscan:5,
  })
  return <ol ref={ref} role="list" id={listId} aria-label={label??"调用来源"} className="m-0 min-w-0 p-0"
    style={{position:'relative',height:Math.min(height*sources.length,300),overflowY:'auto',overflowX:'hidden'}}>
    <li role="presentation" aria-hidden="true" style={{height:virtual.getTotalSize(),padding:0,margin:0,border:0,visibility:'hidden'}}/>
    {virtual.getVirtualItems().map(item=>{
      const source=sources[item.index]
      return <Row key={source.id} source={source} index={offset+item.index} active={source.id===activeId}
        size={total??sources.length} style={{position:'absolute',top:item.start,left:0,width:'100%',height:item.size,boxSizing:'border-box'}}/>
    })}
  </ol>
}

export default function AISources({ sources, label, onCollapse, defaultOpen = true, total, offset = 0, virtualRowHeight, activeId }: AISourcesProps) {
  const listId = useId();
  const [open, setOpen] = useState(defaultOpen);
  if (!sources.length) return label ? <div><h2>{label}</h2><p>暂无记录</p></div> : null;
  return (
    <MotionConfig reducedMotion="user">
      <div className="min-w-0" data-state={open ? "open" : "closed"}>
        {label && (
          <h2>
            <ControlButton
              type="button"
              aria-controls={listId}
              aria-expanded={open}
              onClick={() => {
                if (open) onCollapse?.();
                setOpen(!open);
              }}
            >
              {!open && (
                <span aria-hidden="true" className="inline-flex -space-x-1.5">
                  {sources.slice(0, STACKED).map(source => <Mark kind={source.kind} initial={source.initial} key={source.id} />)}
                </span>
              )}
              {total === undefined ? <><span>{label}</span><small>{sources.length}</small></> :
                <span>{total} {label}</span>}
              <motion.span
                aria-hidden="true"
                className="inline-flex text-[var(--gold)]"
                initial={false}
                animate={{ rotate: open ? 180 : 0 }}
                transition={{ duration: 0.16, ease: [0.23, 1, 0.32, 1] }}
              >
                <ChevronDown />
              </motion.span>
            </ControlButton>
          </h2>
        )}
        {open&&virtualRowHeight&&virtualRowHeight>0
          ? <VirtualSources listId={listId} height={virtualRowHeight} sources={sources} label={label} activeId={activeId} offset={offset} total={total}/>
          : <ol role="list" id={listId} aria-label={label ?? "调用来源"} hidden={!open} className="m-0 min-w-0 p-0">
          {open && sources.map((source, index) => <Row source={source} index={offset + index} key={source.id} />)}
        </ol>}
      </div>
    </MotionConfig>
  );
}
