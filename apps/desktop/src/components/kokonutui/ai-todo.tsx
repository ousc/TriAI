"use client";

/**
 * @author: @kokonutui
 * @description: AI Todo
 * @version: 1.0.0
 * @date: 2026-12-07
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { ChevronRight, CircleAlert, CircleSlash } from "lucide-react";
import {
  AnimatePresence,
  LayoutGroup,
  MotionConfig,
  motion,
  useReducedMotion,
} from "motion/react";
import { type ComponentProps, type ReactNode, useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/Button";
import "./ai-todo.css";

export type TodoStatus = "pending" | "in_progress" | "completed" | "failed" | "cancelled";

export interface TodoItem {
  id: string;
  content: string;
  status: TodoStatus;
  action?: ReactNode;
  details?: ReactNode;
  feedback?: ReactNode;
}

export interface AITodoProps
  extends Omit<ComponentProps<"div">, "children" | "title" | "onSelect"> {
  todos: TodoItem[];
  title?: string;
  selected?: string;
  hasMore?: boolean;
  onSelect: (id: string) => void;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
/** Let the completion check draw before moving a task to history. */
const SETTLE_MS = 700;
const FRESH_MS = 1200;

// Only an observed transition plays the completion animation. Earlier pages
// and reset receipts may already contain completed jobs.
function useSettled(todos: TodoItem[]) {
  const [settled, setSettled] = useState<Set<string>>(() =>
    new Set(todos.filter((t) => t.status === "completed").map((t) => t.id))
  );
  const known = useRef(new Set(todos.map((t) => t.id)));
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());

  useEffect(() => {
    const live = timers.current;
    const complete = new Set(todos.filter(t => t.status === "completed").map(t => t.id));
    for (const [id, timer] of live) {
      if (!complete.has(id)) {
        clearTimeout(timer);
        live.delete(id);
      }
    }
    const next = new Set([...settled].filter(id => complete.has(id)));
    for (const id of complete) {
      if (!known.current.has(id)) next.add(id);
      if (!next.has(id) && !live.has(id)) {
        live.set(id, setTimeout(() => {
          live.delete(id);
          setSettled(ids => new Set(ids).add(id));
        }, SETTLE_MS));
      }
    }
    known.current = new Set(todos.map(t => t.id));
    if (next.size !== settled.size || [...next].some(id => !settled.has(id))) setSettled(next);
  }, [todos, settled]);

  useEffect(() => {
    const live = timers.current;
    return () => {
      for (const timer of live.values()) clearTimeout(timer);
      live.clear();
    };
  }, []);

  return settled;
}

function subscribePreference(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {attributes:true, attributeFilter:["data-reduce-motion"]});
  return () => observer.disconnect();
}
const appReduced = () => document.documentElement.hasAttribute("data-reduce-motion");

export default function AITodo({
  todos, title = "索引队列", selected, hasMore, onSelect, className, ...props
}: AITodoProps) {
  const systemReduced = useReducedMotion();
  const reduced = useSyncExternalStore(subscribePreference, appReduced) || !!systemReduced;
  const doneId = useId();
  const settled = useSettled(todos);
  const [doneOpen, setDoneOpen] = useState(false);
  const done = todos.filter(t => t.status === "completed" && settled.has(t.id));
  const left = todos.filter(t => t.status !== "completed" || !settled.has(t.id));
  const count = todos.filter(t => t.status === "completed").length;
  const finished = !hasMore && todos.length > 0 && count === todos.length;

  // Tasks that arrive after mount get a short highlight.
  const known = useRef(new Set(todos.map((t) => t.id)));
  const [fresh, setFresh] = useState<string[]>([]);
  useEffect(() => {
    const added = todos.map((t) => t.id).filter((id) => !known.current.has(id));
    if (added.length > 0) {
      known.current = new Set(todos.map(t => t.id));
      setFresh((ids) => [...ids, ...added]);
    }
  }, [todos]);
  useEffect(() => {
    if (fresh.length === 0) {
      return;
    }
    const fade = setTimeout(() => setFresh([]), FRESH_MS);
    return () => clearTimeout(fade);
  }, [fresh]);

  const row = (todo: TodoItem) => (
    <Row key={todo.id} todo={todo} fresh={fresh.includes(todo.id)}
      selected={selected === todo.id} reduced={reduced} onSelect={onSelect}/>
  );
  return (
    <MotionConfig reducedMotion={reduced ? "always" : "user"}>
      <div {...props} className={cn("tri-todo", className)}>
        <div className="tri-todo-title">
          <Ring done={count} total={todos.length} />
          <strong>{title}</strong>
          <span aria-hidden="true">{reduced ? count : <Rolling value={count} />} / {todos.length}</span>
          <span className="visually-hidden">已加载 {todos.length} 项，完成 {count} 项</span>
        </div>
        <LayoutGroup id={doneId}>
          <ul aria-label={title}>{left.map(row)}</ul>
          {done.length > 0 && (
            <motion.div layout="position" transition={{ duration: 0.3, ease: EASE_OUT }}>
              <Button aria-controls={doneId} aria-expanded={doneOpen}
                className="tri-todo-done" type="button"
                onClick={() => setDoneOpen(open => !open)}>
                <ChevronRight aria-hidden="true"/>
                {finished ? "全部完成" : "已完成"} · {done.length}
              </Button>
              <ul id={doneId} hidden={!doneOpen} aria-label="已完成">
                {doneOpen && done.map(row)}
              </ul>
            </motion.div>
          )}
        </LayoutGroup>
      </div>
    </MotionConfig>
  );
}

function Row({ todo, fresh, selected, onSelect, reduced }: {
  reduced: boolean;
  todo: TodoItem;
  fresh: boolean;
  selected: boolean;
  onSelect: (id: string) => void;
}) {
  const detailId = useId();
  return <motion.li className="tri-todo-row" data-state={todo.status} data-fresh={fresh || undefined}
    layout="position" layoutId={todo.id} transition={{ duration: 0.3, ease: EASE_OUT }}>
    <div className="tri-todo-line">
      <Button type="button" aria-expanded={selected} aria-controls={selected ? detailId : undefined}
        className="tri-todo-target" onClick={() => onSelect(todo.id)}>
        <Check status={todo.status} reduced={reduced}/>
        <span className="tri-todo-text">{todo.content}</span>
        <ChevronRight aria-hidden="true"/>
      </Button>
      {todo.action}
    </div>
    {todo.feedback}
    {selected && <div id={detailId} className="tri-todo-detail">{todo.details}</div>}
  </motion.li>;
}

// Keep cancelled and failed receipts distinct from a completed index.
function Check({ status, reduced }: { status: TodoStatus; reduced: boolean }) {
  const complete = status === "completed";
  // One ring goes out when a task finishes here, not when it mounts done.
  const [burst, setBurst] = useState(0);
  const previous = useRef(status);
  useEffect(() => {
    if (previous.current !== "completed" && status === "completed") {
      setBurst((b) => b + 1);
    }
    previous.current = status;
  }, [status]);
  if (status === "failed") return <CircleAlert aria-hidden="true"/>;
  if (status === "cancelled") return <CircleSlash aria-hidden="true"/>;
  return (
    <span aria-hidden="true" className="tri-todo-check relative size-4 shrink-0">
      <svg
        aria-hidden="true"
        className={cn(
          "absolute inset-0 size-4 transition-colors duration-200",
          status === "in_progress"
            ? "text-amber-300"
            : "text-slate-400"
        )}
        fill="none"
        viewBox="0 0 16 16"
      >
        <circle
          cx="8"
          cy="8"
          r="6.75"
          stroke="currentColor"
          strokeDasharray={status === "pending" ? "2.4 2.1" : undefined}
          strokeWidth="1.5"
        />
      </svg>
      {status === "in_progress" ? (
        <motion.svg
          animate={reduced ? undefined : { rotate: 360 }}
          aria-hidden="true"
          className="absolute inset-0 size-4 text-amber-300"
          transition={{
            duration: 2.4,
            ease: "linear",
            repeat: Number.POSITIVE_INFINITY,
          }}
          viewBox="0 0 16 16"
        >
          <path d="M8 3.5a4.5 4.5 0 0 1 0 9z" fill="currentColor" />
        </motion.svg>
      ) : null}
      {!reduced && burst > 0 ? (
        <motion.span
          animate={{ opacity: 0, scale: 2 }}
          className="absolute inset-0 rounded-full ring-2 ring-amber-200/60"
          initial={{ opacity: 0.8, scale: 1 }}
          key={burst}
          transition={{ duration: 0.55, ease: EASE_OUT }}
        />
      ) : null}
      <span
        className={cn(
          "absolute inset-0 flex items-center justify-center rounded-full bg-amber-200 text-slate-950 transition-[opacity,scale] duration-200 motion-reduce:transition-none",
          complete ? "scale-100 opacity-100" : "scale-90 opacity-0"
        )}
      >
        <svg
          aria-hidden="true"
          className="size-2.5"
          fill="none"
          viewBox="0 0 12 12"
        >
          <motion.path
            animate={{ pathLength: complete ? 1 : 0 }}
            d="M2.5 6.2 5 8.6l4.5-5"
            initial={false}
            stroke="currentColor"
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth="2.2"
            transition={reduced ? { duration: 0 } : { duration: 0.25, ease: EASE_OUT, delay: 0.08 }}
          />
        </svg>
      </span>
    </span>
  );
}

/** Only count verified completion receipts on this page. */
function Ring({ done, total }: { done: number; total: number }) {
  const id = useId();
  const r = 7;
  const c = 2 * Math.PI * r;
  return (
    <svg
      aria-hidden="true"
      className="size-[18px] shrink-0 -rotate-90"
      viewBox="0 0 18 18"
    >
      <defs>
        <linearGradient id={id} x1="0" x2="1" y1="0" y2="1">
          <stop offset="0%" stopColor="#ffe7a4" />
          <stop offset="100%" stopColor="#c68635" />
        </linearGradient>
      </defs>
      <circle
        className="stroke-slate-600"
        cx="9"
        cy="9"
        fill="none"
        r={r}
        strokeWidth="2"
      />
      <circle
        className="transition-[stroke-dashoffset] duration-500 ease-[cubic-bezier(0.23,1,0.32,1)]"
        cx="9"
        cy="9"
        fill="none"
        r={r}
        stroke={`url(#${id})`}
        strokeDasharray={c}
        strokeDashoffset={total === 0 ? c : c * (1 - done / total)}
        strokeLinecap="round"
        strokeWidth="2"
      />
    </svg>
  );
}
const ROLL = {
  enter: (d: number) => ({ y: `${-d * 100}%`, opacity: 0 }),
  center: { y: "0%", opacity: 1 },
  exit: (d: number) => ({ y: `${d * 100}%`, opacity: 0 }),
};

/** A number that rolls up or down when it changes. */
function Rolling({ value }: { value: number }) {
  const previous = useRef(value);
  const direction = value < previous.current ? -1 : 1;
  useEffect(() => {
    previous.current = value;
  }, [value]);
  return (
    <span className="relative inline-flex h-4 overflow-hidden">
      <AnimatePresence custom={direction} initial={false} mode="popLayout">
        <motion.span
          animate="center"
          className="block leading-4"
          custom={direction}
          exit="exit"
          initial="enter"
          key={value}
          transition={{ duration: 0.25, ease: EASE_OUT }}
          variants={ROLL}
        >
          {value}
        </motion.span>
      </AnimatePresence>
    </span>
  );
}
