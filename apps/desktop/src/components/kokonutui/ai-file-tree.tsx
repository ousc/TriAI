"use client";

/**
 * @author: @kokonutui
 * @description: AI File Tree
 * @version: 1.0.0
 * @date: 2026-12-07
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 *
 * triAI adaptation: authorized repository folders and tracked revisions.
 * A branch containing "/" is one reference, never a filesystem path.
 */
import { ChevronRight, File, Folder, FolderOpen, GitBranch, GitCommitHorizontal } from "lucide-react";
import { MotionConfig, motion, useReducedMotion } from "motion/react";
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "@/lib/utils";

export interface RevisionNode {
  id: string;
  kind: "branch" | "commit";
  name: string;
  missing: boolean;
  primary: boolean;
}
interface AIFileTreeProps {
  repositories: readonly string[];
  repository: string;
  revisions: RevisionNode[];
  selected?: string;
  busy: boolean;
  onExpand: (repository: string) => void;
  onSelect: (tracking: string) => void;
  restoreFocus: () => boolean;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const INDENT = 14;

export default function AIFileTree({
  repositories, repository, revisions, selected, busy, onExpand, onSelect, restoreFocus,
}: AIFileTreeProps) {
  const list = useRef<HTMLUListElement>(null);
  const [open, setOpen] = useState(true);
  const [focus, setFocus] = useState<string>();
  const reduced = useReducedMotion();
  const active = "repo:" + repository;
  const cursor = focus && (repositories.some(id => focus === "repo:" + id) ||
    (open && revisions.some(node => focus === "ref:" + node.id))) ? focus : active;
  useLayoutEffect(() => {
    if (restoreFocus()) list.current?.querySelector<HTMLElement>('[aria-current="true"]')?.focus();
  }, [repository, restoreFocus]);

  function toggle(id: string) {
    if (id === repository) setOpen(value => !value);
    else onExpand(id);
  }
  return (
    <MotionConfig reducedMotion="user">
      <ul ref={list} role="tree" className="revision-tree" aria-label="仓库与版本"
        aria-busy={busy} onKeyDown={move}>
        {repositories.map(id => {
          const current = id === repository;
          const expanded = current && open;
          const key = "repo:" + id;
          const Icon = expanded ? FolderOpen : Folder;
          return (
            <li role="treeitem" key={key} data-row="" aria-label={"仓库 · " + id}
              aria-current={current || undefined} aria-expanded={expanded}
              tabIndex={cursor === key ? 0 : -1}
              onFocus={e => { if (e.target === e.currentTarget) setFocus(key); }}
              onClick={e => { e.currentTarget.focus(); toggle(id); }}>
              <div className={cn("revision-line", current && "text-primary")}>
                <motion.span aria-hidden="true" animate={{rotate: expanded ? 90 : 0}}
                  transition={{duration: reduced ? 0 : 0.18, ease: EASE_OUT}}>
                  <ChevronRight/>
                </motion.span>
                <Icon aria-hidden="true"/>
                <bdi title={id}>{id}</bdi>
                {current && <small>{revisions.length} 个跟踪目标</small>}
              </div>
              {expanded && revisions.length > 0 && <ul role="group">
                {revisions.map(node => {
                  const CommitIcon = node.kind === "branch" ? GitBranch : GitCommitHorizontal;
                  const label = node.kind === "branch" ? "分支" : "固定提交";
                  const row = "ref:" + node.id;
                  return <li role="treeitem" data-row="" key={row}
                    aria-label={[label, node.name, node.id, node.primary && "默认", node.missing && "引用失联"].filter(Boolean).join(" · ")}
                    aria-selected={selected === node.id} tabIndex={cursor === row ? 0 : -1}
                    onFocus={() => setFocus(row)}
                    onClick={e => { e.stopPropagation(); e.currentTarget.focus(); onSelect(node.id); }}>
                    <div className="revision-line" style={{paddingInlineStart: 6 + INDENT * 2}}>
                      <CommitIcon aria-hidden="true"/>
                      <bdi title={node.name}>{label} · {node.name}</bdi>
                      <small>{node.id}{node.primary && " · 默认"}{node.missing && " · 引用失联"}</small>
                    </div>
                  </li>;
                })}
              </ul>}
            </li>
          );
        })}
      </ul>
    </MotionConfig>
  );
}

function move(event: KeyboardEvent<HTMLUListElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.nativeEvent.isComposing) return;
    const rows = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("[data-row]"));
    const at = rows.indexOf(event.target as HTMLElement);
    if (at < 0) return;
    const row = rows[at];
    const expanded = row.getAttribute("aria-expanded");
    let next: HTMLElement | undefined;
    switch (event.key) {
      case "Home": next = rows[0]; break;
      case "End": next = rows.at(-1); break;
      case "ArrowDown": next = rows[at + 1]; break;
      case "ArrowUp": next = rows[at - 1]; break;
      case "ArrowLeft":
        if (expanded === "true") row.click();
        else next = row.parentElement?.closest<HTMLElement>("[data-row]") ?? undefined;
        break;
      case "ArrowRight":
        if (expanded === "false") row.click();
        if (expanded === "true") next = row.querySelector<HTMLElement>("[data-row]") ?? undefined;
        break;
      case "Enter": case " ": row.click(); break;
      default: return;
    }
    event.preventDefault();
    next?.focus();
  }

export function DirectoryTree({ description, children }: {description:string; children:ReactNode}) {
  const tree = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    const root = tree.current;
    if (!root || root.querySelector('[data-row][tabindex="0"]')) return;
    const first = root.querySelector<HTMLElement>("[data-row]");
    if (first) first.tabIndex = 0;
  });
  return <MotionConfig reducedMotion="user">
    <ul ref={tree} role="tree" aria-label="发布文件" aria-describedby={description} className="revision-tree"
      onKeyDown={move} onFocus={event => {
        if (!event.target.hasAttribute("data-row")) return;
        const previous = event.currentTarget.querySelector<HTMLElement>('[data-row][tabindex="0"]');
        if (previous) previous.tabIndex = -1;
        event.target.tabIndex = 0;
      }}>
      {children}
    </ul>
  </MotionConfig>;
}

export function DirectoryRow({ name, depth, expanded, selected, activate, children }: {
  name:string; depth:number; expanded?:boolean; selected:boolean; activate:()=>void; children?:ReactNode
}) {
  const reduced = useReducedMotion();
  const Icon = expanded === undefined ? File : expanded ? FolderOpen : Folder;
  return <li role="treeitem" data-row="" aria-label={name} aria-expanded={expanded}
    aria-selected={selected} tabIndex={-1}
    onClick={event => {
      event.stopPropagation();
      event.currentTarget.focus();
      activate();
    }}>
    <div className="revision-line" style={{paddingInlineStart: 6 + INDENT * Math.min(depth, 6)}}>
      {expanded !== undefined && <motion.span aria-hidden="true" animate={{rotate: expanded ? 90 : 0}}
        transition={{duration: reduced ? 0 : 0.18, ease: EASE_OUT}}>
        <ChevronRight/>
      </motion.span>}
      <Icon aria-hidden="true"/>
      <bdi title={name}>{name}</bdi>
    </div>
    {expanded && <ul role="group" onClick={event => event.stopPropagation()}>{children}</ul>}
  </li>;
}
