"use client";

/**
 * @author: @kokonutui
 * @description: AI Tool Calls
 * @version: 1.1.0
 * @date: 2026-10-31
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import {
  CalendarCheck,
  ChevronRight,
  FileText,
  Search,
  Wrench,
} from "lucide-react";
import { AnimatePresence, MotionConfig, motion, useReducedMotion } from "motion/react";
import {
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { cn } from "@/lib/utils";

// The host emits event labels, not durations or per-tool success flags.
type ToolCallItem = { id: string; tool: string };
type Props = { tools: readonly string[]; running: boolean };

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const FOLD_DELAY = 650;
const SEARCH_TOOL = /search|检索|查询|查找/i;
const READ_TOOL = /read|fetch|page|file|读取|版本|证据/i;
const BOOK_TOOL = /schedule|计划/i;
const iconFor = (tool: string) => {
  if (SEARCH_TOOL.test(tool)) {
    return Search;
  }
  if (READ_TOOL.test(tool)) {
    return FileText;
  }
  if (BOOK_TOOL.test(tool)) {
    return CalendarCheck;
  }
  return Wrench;
};

/** A tint per kind of tool, so the folded stack reads at a glance. */
const tintFor = (tool: string) => {
  if (SEARCH_TOOL.test(tool)) {
    return "bg-sky-50 text-sky-600 ring-sky-600/15 dark:bg-sky-950 dark:text-sky-300 dark:ring-sky-400/20";
  }
  if (READ_TOOL.test(tool)) {
    return "bg-violet-50 text-violet-600 ring-violet-600/15 dark:bg-violet-950 dark:text-violet-300 dark:ring-violet-400/20";
  }
  if (BOOK_TOOL.test(tool)) {
    return "bg-orange-50 text-orange-600 ring-orange-600/15 dark:bg-orange-950 dark:text-orange-300 dark:ring-orange-400/20";
  }
  return "bg-white text-zinc-500 ring-black/[0.08] dark:bg-zinc-900 dark:text-zinc-400 dark:ring-white/10";
};

/** The same tints as text only, for the icons in the open list. */
const inkFor = (tool: string) => {
  if (SEARCH_TOOL.test(tool)) {
    return "text-sky-600 dark:text-sky-400";
  }
  if (READ_TOOL.test(tool)) {
    return "text-violet-600 dark:text-violet-400";
  }
  if (BOOK_TOOL.test(tool)) {
    return "text-orange-600 dark:text-orange-400";
  }
  return "text-zinc-500 dark:text-zinc-400";
};

/**
 * Folds the list away a beat after the last call ends, then shows the
 * answer. A reply that was already done when it mounted starts folded.
 */
function useFold(finished: boolean) {
  // Once you fold or open it yourself, finishing leaves it that way.
  const touched = useRef(false);
  const [doneAtMount] = useState(finished);
  const [open, setOpen] = useState(!doneAtMount);
  const [answered, setAnswered] = useState(doneAtMount);

  useEffect(() => {
    if (!finished) {
      // More calls after a pause: open again, unless they folded it.
      if (answered) {
        setAnswered(false);
        if (!touched.current) {
          setOpen(true);
        }
      }
      return;
    }
    if (answered) {
      return;
    }
    const fold = setTimeout(() => {
      if (!touched.current) {
        setOpen(false);
      }
      setAnswered(true);
    }, FOLD_DELAY);
    return () => clearTimeout(fold);
  }, [finished, answered]);

  const toggle = () => {
    touched.current = true;
    setOpen((o) => !o);
  };

  return { doneAtMount, open, toggle, answered };
}

export default function AIToolCalls({ tools, running }: Props) {
  const listId = useId();
  const calls = tools.map((tool, index) => ({ id: String(index), tool }));
  const finished = !running;
  const summary = `工具记录 · ${calls.length} 条`;
  const { doneAtMount, open, toggle } = useFold(finished);
  if (!calls.length) return null;
  return (
    <MotionConfig reducedMotion="user">
      <div
        data-state={finished ? "done" : "running"}
        className="my-2 flex min-w-0 w-full flex-col text-left"
      >
          <div>
            <CallsToggle
              calls={calls}
              finished={finished}
              listId={listId}
              onToggle={toggle}
              open={open}
              still={doneAtMount}
              summary={summary}
            />

            <AnimatePresence initial={false}>
              {open && (
                <motion.div
                  animate={{ height: "auto", opacity: 1 }}
                  className="overflow-hidden"
                  exit={{ height: 0, opacity: 0 }}
                  id={listId}
                  initial={{ height: 0, opacity: 0 }}
                  transition={{ duration: 0.3, ease: EASE_OUT }}
                >
                  <ol className="ml-[9.5px] border-zinc-200 border-l pt-1 pl-[18px] dark:border-zinc-700/80">
                    <AnimatePresence initial={false}>
                      {calls.map((call) => (
                        <CallRow
                          call={call}
                          key={call.id}
                        />
                      ))}
                    </AnimatePresence>
                  </ol>
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        <p aria-live="polite" className="sr-only">
          {finished ? summary : calls[calls.length - 1].tool}
        </p>
      </div>
    </MotionConfig>
  );
}

/** The line that folds the list: a spinner while it runs, then the summary. */
function CallsToggle({
  calls,
  finished,
  listId,
  onToggle,
  open,
  still,
  summary,
}: {
  calls: ToolCallItem[];
  finished: boolean;
  listId: string;
  onToggle: () => void;
  open: boolean;
  still: boolean;
  summary: string;
}) {
  return (
    <button
      aria-controls={listId}
      aria-expanded={open}
      className="group flex h-7 items-center gap-2 rounded-md text-[13px] outline-hidden focus-visible:ring-2 focus-visible:ring-zinc-400/50"
      onClick={onToggle}
      type="button"
    >
      <AnimatePresence initial={false} mode="popLayout">
        {finished ? (
          <motion.span
            animate={{ opacity: 1 }}
            className="flex items-center"
            initial={{ opacity: 0 }}
            key="stack"
            transition={{ duration: 0.2 }}
          >
            <IconStack calls={calls.slice(-3)} still={still} />
          </motion.span>
        ) : (
          <motion.span
            className="flex size-5 items-center justify-center"
            exit={{ opacity: 0 }}
            key="spin"
          >
            <Spinner />
          </motion.span>
        )}
      </AnimatePresence>
      <AnimatePresence initial={false} mode="popLayout">
        <motion.span
          animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
          className={cn(
            "font-medium transition-colors duration-150",
            finished
              ? "text-zinc-600 group-hover:text-zinc-900 dark:text-zinc-400 dark:group-hover:text-zinc-100"
              : "text-zinc-900 dark:text-zinc-100"
          )}
          exit={{ opacity: 0, y: -4, filter: "blur(2px)" }}
          initial={{ opacity: 0, y: 4, filter: "blur(2px)" }}
          key={finished ? "used" : "working"}
          transition={{ duration: 0.2, ease: EASE_OUT }}
        >
          {finished ? summary : "处理中"}
        </motion.span>
      </AnimatePresence>
      <ChevronRight
        aria-hidden="true"
        className={cn(
          "size-3.5 text-zinc-400 transition-transform duration-200 ease-[cubic-bezier(0.23,1,0.32,1)] dark:text-zinc-500",
          open && "rotate-90"
        )}
      />
    </button>
  );
}

function IconStack({
  calls,
  still,
}: {
  calls: ToolCallItem[];
  still: boolean;
}) {
  return calls.map((call, i) => {
    const Icon = iconFor(call.tool);
    return (
      <motion.span
        animate={{ x: 0, opacity: 1 }}
        className={cn(
          "-ml-1.5 flex size-5 items-center justify-center rounded-full ring-1 first:ml-0",
          tintFor(call.tool)
        )}
        initial={still ? false : { x: -6 * i, opacity: 0 }}
        key={call.id}
        style={{ zIndex: calls.length - i }}
        transition={{ duration: 0.3, ease: EASE_OUT }}
      >
        <Icon className="size-2.5" />
      </motion.span>
    );
  });
}

function CallRow({ call }: { call: ToolCallItem }) {
  const Icon = iconFor(call.tool);
  return (
    <motion.li
      animate={{ opacity: 1 }}
      className="list-none"
      initial={{ opacity: 0 }}
      transition={{ duration: 0.18, ease: EASE_OUT }}
    >
      <div className="flex min-h-7 items-center gap-2 text-[13px] text-zinc-600 dark:text-zinc-400">
        <Icon aria-hidden="true" className={cn("size-3.5 shrink-0",inkFor(call.tool))} />
        <bdi className="min-w-0 break-words">{call.tool}</bdi>
      </div>
    </motion.li>
  );
}

function Spinner() {
  const still = useReducedMotion();
  return (
    <motion.svg
      animate={{ rotate: still ? 0 : 360 }}
      aria-hidden="true"
      className="size-3.5 text-zinc-900 dark:text-zinc-100"
      fill="none"
      transition={{
        duration: 0.6,
        ease: "linear",
        repeat: still ? 0 : Number.POSITIVE_INFINITY,
      }}
      viewBox="0 0 16 16"
    >
      <circle
        cx="8"
        cy="8"
        opacity="0.15"
        r="6.25"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        d="M8 1.75a6.25 6.25 0 0 1 6.25 6.25"
        stroke="currentColor"
        strokeLinecap="round"
        strokeWidth="1.5"
      />
    </motion.svg>
  );
}
