"use client";

/**
 * AI Sources · Kokonut UI 1.0.0 · MIT (see LICENSE)
 * Desktop adaptation: source IDs belong to a pinned explanation. No URL,
 * network lookup or deferred unmount of an authorized excerpt.
 */
import { ArrowUpRight, ChevronDown, FileCode2, FileText, Activity, Hexagon } from "lucide-react";
import { MotionConfig, motion } from "motion/react";
import { type ComponentProps, type ReactNode, useId, useState } from "react";
import { cn } from "@/lib/utils";

const icons = { code: FileCode2, document: FileText, runtime: Activity, record: Hexagon };
const STACKED = 3;

export interface Source {
  id: string;
  kind: keyof typeof icons;
  title: string;
  content?: ReactNode;
}

export interface AISourcesProps {
  sources: readonly Source[];
  /** A single call has no intermediate folder between its result and its disclosure. */
  label?: string;
  onCollapse?: () => void;
}

function Mark({ kind }: Pick<Source, "kind">) {
  const Icon = Object.hasOwn(icons, kind) ? icons[kind] : icons.record;
  return (
    <span aria-hidden="true" className="inline-flex size-6 shrink-0 items-center justify-center rounded-full bg-[var(--night)] text-[var(--gold)] ring-1 ring-[var(--line)]">
      <Icon />
    </span>
  );
}

export function SourceToggle({ className, ...props }: Omit<ComponentProps<"button">, "children">) {
  return (
    <button {...props} type="button" className={cn("group/source", className)}>
      <ArrowUpRight aria-hidden="true" className="text-[var(--gold)] transition-transform group-hover/source:translate-x-0.5 group-focus-visible/source:translate-x-0.5 motion-reduce:transition-none" />
      {props["aria-expanded"] ? "收起原文" : "查看原文"}
    </button>
  );
}

function Row({ source, index }: { source: Source; index: number }) {
  return (
    <li className="aux-card list-none transition-colors hover:border-[var(--dim)] focus-within:border-[var(--gold)]">
      <div className="flex min-w-0 items-center gap-2">
        <Mark kind={source.kind} />
        <p className="min-w-0 flex-1">{source.title}</p>
        <small aria-hidden="true" className="tabular-nums">{index + 1}</small>
      </div>
      {source.content}
    </li>
  );
}

export default function AISources({ sources, label, onCollapse }: AISourcesProps) {
  const listId = useId();
  const [open, setOpen] = useState(true);
  if (!sources.length) return label ? <div><h2>{label}</h2><p>暂无记录</p></div> : null;
  return (
    <MotionConfig reducedMotion="user">
      <div className="min-w-0" data-state={open ? "open" : "closed"}>
        {label && (
          <h2>
            <button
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
                  {sources.slice(0, STACKED).map(source => <Mark kind={source.kind} key={source.id} />)}
                </span>
              )}
              <span>{label}</span>
              <small>{sources.length}</small>
              <motion.span
                aria-hidden="true"
                className="inline-flex text-[var(--gold)]"
                initial={false}
                animate={{ rotate: open ? 180 : 0 }}
                transition={{ duration: 0.16, ease: [0.23, 1, 0.32, 1] }}
              >
                <ChevronDown />
              </motion.span>
            </button>
          </h2>
        )}
        <ol role="list" id={listId} aria-label={label ?? "调用来源"} hidden={!open} className="m-0 min-w-0 p-0">
          {open && sources.map((source, index) => <Row source={source} index={index} key={source.id} />)}
        </ol>
      </div>
    </MotionConfig>
  );
}
