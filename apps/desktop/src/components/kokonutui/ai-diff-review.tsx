import {Button as ControlButton} from '@/components/ui/Button'
"use client";

/**
 * @author: @kokonutui
 * @description: AI Diff Review
 * @version: 1.1.0
 * @date: 2026-10-21
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 *
 * triAI adaptation: published relation rows and controlled decisions.
 */
import {
  Check, ChevronRight, FileText, GitCompare, History, Minus, Plus,
  Search, Undo2, X,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { memo, useId, useRef, useState } from "react";
import "../../pages/review/review-motion.css";

const LINE_STYLES = {
  add: "text-[var(--positive)] bg-[var(--positive)]/10",
  remove: "text-[var(--danger)] bg-[var(--danger)]/10",
  change: "text-[var(--gold)] bg-[var(--gold)]/10",
  before: "text-[var(--dim)] bg-[var(--night)]",
  after: "text-[var(--ink)] bg-[var(--hover)]",
  review: "text-[var(--gold)] bg-[var(--gold)]/10",
  rejected: "text-[var(--danger)] bg-[var(--danger)]/10",
  evidence: "text-[var(--gold)]",
  context: "text-[var(--ink)]",
};
const LINE_ICONS = {
  add: Plus, remove: Minus, change: GitCompare, before: History,
  after: ChevronRight, review: FileText, rejected: X, evidence: Search,
  context: null,
};
export type DiffLine = { type: keyof typeof LINE_STYLES; text: string };

// Bound the DOM and accessible name without splitting UTF-16 pairs or CRLF.
// Compute only the two boundaries needed for the requested page.
const PAGE = 4096;
function boundary(text: string, offset: number) {
  if (offset <= 0 || offset >= text.length) return Math.min(offset, text.length);
  const prev = text.charCodeAt(offset - 1);
  return (prev >= 0xd800 && prev <= 0xdbff) || (prev === 13 && text[offset] === "\n")
    ? offset - 1 : offset;
}
export function diffPreview(text: string) {
  return text.length <= 160 ? text : text.slice(0, boundary(text, 160)) + "…";
}

/** Use inside the existing table cell or evidence button. The column
 * heading and status continue to identify the side for screen readers. */
function AIDiffReview({ type, text }: DiffLine) {
  const Icon = LINE_ICONS[type];
  return (
    <span data-diff={type} className={cn(
      "inline-flex max-w-full min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 align-middle",
      LINE_STYLES[type]
    )}>
      {Icon && <Icon aria-hidden="true" size={15} strokeWidth={1.8} className="shrink-0" />}
      <span className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">{text}</span>
    </span>
  );
}
export default memo(AIDiffReview);

export function DiffPages({ type, text, label }: DiffLine & { label: string }) {
  const id = useId();
  const panel = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState({ text, page: 0 });
  if (text !== position.text) setPosition({ text, page: 0 });
  if (text.length <= PAGE) return <span className="tri-diff-fragment"><AIDiffReview type={type} text={text}/></span>;
  const page = position.text === text ? position.page : 0;
  const last = Math.ceil(text.length / PAGE) - 1;
  function go(next: number) {
    if (next >= 0 && next <= last) {
      if (panel.current) panel.current.scrollTop = 0;
      setPosition({ text, page: next });
    }
  }
  return (
    <div role="group" aria-label={label + "分段"} onKeyDown={event => {
      if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 ||
          event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
      const next = event.key === "Home" ? 0 : event.key === "End" ? last :
        event.key === "ArrowLeft" ? page - 1 : event.key === "ArrowRight" ? page + 1 : null;
      if (next === null) return;
      event.preventDefault();
      event.stopPropagation();
      go(next);
    }}>
      <div className="aux-line">
        <ControlButton type="button" aria-controls={id} aria-disabled={page === 0}
          onClick={() => go(page - 1)}>上一段</ControlButton>
        <small role="status">{page + 1} / {last + 1}</small>
        <ControlButton type="button" aria-controls={id} aria-disabled={page === last}
          onClick={() => go(page + 1)}>下一段</ControlButton>
      </div>
      <div id={id} ref={panel} className="max-h-72 overflow-auto" tabIndex={0}>
        <span key={page} className="tri-diff-fragment">
          <AIDiffReview type={type} text={text.slice(boundary(text, page * PAGE), boundary(text, (page + 1) * PAGE))}/>
        </span>
      </div>
    </div>
  );
}

// Each published R51 row counts once. A changed basis is neither a removal
// nor an addition. Do not extrapolate totals beyond pages already returned.
export function ChangeBar({ lines }: { lines: readonly DiffLine[] }) {
  const count = { add: 0, remove: 0, change: 0 };
  for (const { type } of lines) {
    if (type === "add" || type === "remove" || type === "change") count[type]++;
  }
  const total = count.add + count.remove + count.change;
  if (!total) return null;
  return (
    <div className="aux-line tri-diff-summary" role="group" aria-label="已加载的主张变化">
      <span className="flex h-1.5 w-24 overflow-hidden rounded-full" aria-hidden="true">
        <span className="bg-[var(--positive)]" style={{flex:count.add}}/>
        <span className="bg-[var(--danger)]" style={{flex:count.remove}}/>
        <span className="bg-[var(--gold)]" style={{flex:count.change}}/>
      </span>
      <small>新增 {count.add} · 撤回 {count.remove} · 依据改变 {count.change}</small>
    </div>
  );
}

/** A proposal can annotate the original fragment without replacing it.
 * Preserve the complete text of both fields, including whitespace. */
export const ReviewHunk = memo(function ReviewHunk({ original, proposal }: { original: string; proposal: string }) {
  return (
    <dl className="my-3 items-baseline" aria-label="审核对照">
      <dt>原片段</dt><dd className="min-w-0" style={{textAlign:"start"}}><DiffPages label="原片段" type="before" text={original}/></dd>
      <dt>提议</dt><dd className="min-w-0" style={{textAlign:"start"}}><DiffPages label="提议" type="after" text={proposal}/></dd>
    </dl>
  );
});

const ACTIONS = {
  confirm: {label:"确认", icon:Check, color:"var(--positive)"},
  reject: {label:"否决", icon:X, color:"var(--danger)"},
  withdraw: {label:"撤回决定", icon:Undo2, color:"var(--gold)"},
};
export type ReviewAction = keyof typeof ACTIONS;

// This component never advances the decision state. The owner checks the
// current authorization and the publication receipt for this candidate.
export function ReviewActions({ allowed, disabled, onDecision }: {
  allowed: readonly ReviewAction[];
  disabled: boolean;
  onDecision: (action: ReviewAction) => void;
}) {
  return (
    <div className="aux-line" role="group" aria-label="审核操作">
      {allowed.map(action => {
        const { label, icon: Icon, color } = ACTIONS[action];
        return (
          <ControlButton key={action} type="button" disabled={disabled} onClick={() => onDecision(action)}>
            <Icon aria-hidden="true" size={16} strokeWidth={1.8} style={{color}}/>{label}
          </ControlButton>
        );
      })}
    </div>
  );
}
