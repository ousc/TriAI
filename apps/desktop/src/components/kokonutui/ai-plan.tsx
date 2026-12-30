"use client";

/**
 * @author: @kokonutui
 * @description: AI Plan
 * @version: 1.0.0
 * @date: 2026-12-07
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Ban, ChevronRight, ListChecks, X } from "lucide-react";
import { MotionConfig, motion, useReducedMotion } from "motion/react";
import { type ReactNode, useEffect, useId, useRef, useState, useSyncExternalStore } from "react";
import { Button } from "../ui/Button";
import { phases, type Phase } from "../../pages/tasks/jobs";
import "./ai-plan.css";

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const stages: readonly Phase[] = ["queued", "capturing", "analyzing", "merging", "committing", "indexing"];

function watchPreference(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-reduce-motion"] });
  return () => observer.disconnect();
}

// The host can jump from queued directly to indexing, or finish after a
// no-op capture. Do not mark optional stages as done just from the final phase.
function checkpoints(previous: readonly Phase[], phase: Phase): readonly Phase[] {
  const index = stages.indexOf(phase);
  if (index >= 0 && phase !== "indexing") return stages.slice(0, index + 1);
  if (phase === "indexing" && !previous.length) return ["queued", phase];
  return [...previous, phase];
}

type Status = "done" | "running" | "observed" | "failed" | "cancelled";
const stepLabels: Record<Phase, string> = {
  queued: "进入队列", capturing: "采集修订", analyzing: "分析代码", merging: "合并结果",
  committing: "提交变更", indexing: "更新索引", completed: "任务完成", failed: "任务失败", cancelled: "任务已取消",
};

// The parent keys the plan by job ID so retried jobs start with a clean rail.
export default function IndexPlan({ phase }: { phase: Phase }) {
  const listId = useId();
  const reducedByApp = useSyncExternalStore(watchPreference,
    () => document.documentElement.hasAttribute("data-reduce-motion"), () => true);
  const reduced = !!useReducedMotion() || reducedByApp;
  const finished = phase === "completed";
  const interrupted = phase === "failed" || phase === "cancelled";
  const [history, setHistory] = useState(() => checkpoints([], phase));
  const steps = history.at(-1) === phase ? history : checkpoints(history, phase);
  if (steps !== history) setHistory(steps);
  const [open, setOpen] = useState(!finished);
  const touched = useRef(false);
  useEffect(() => {
    if (!finished || !open || touched.current) return;
    const fold = setTimeout(() => {
      if (!touched.current) setOpen(false);
    }, 1200);
    return () => clearTimeout(fold);
  }, [finished, open]);

  const rows = steps.map((id, index) => {
    const last = index === steps.length - 1;
    // No error location is present in a terminal snapshot. The previous
    // visible phase may have finished, failed, or been skipped since polling.
    let status: Status = "done";
    if (last) {
      if (phase === "failed" || phase === "cancelled") status = phase;
      else if (!finished) status = "running";
    } else if (interrupted && index === steps.length - 2) status = "observed";
    return { id, status, last };
  });

  return (
    <MotionConfig reducedMotion={reduced ? "always" : "user"}>
      <div className="index-plan" data-phase={phase}>
        <Button type="button" aria-controls={listId} aria-expanded={open}
          onClick={() => { touched.current = true; setOpen(value => !value); }}>
          <ListChecks aria-hidden="true" />
          <span>索引进度</span>
          <span className="index-plan-status" aria-live="polite">{phases[phase]}</span>
          <ChevronRight aria-hidden="true" />
        </Button>
        <div className="index-plan-segments" aria-hidden="true">
          {rows.map(({ id, status }, index) => (
            <span key={id} data-state={status}>
              <span style={{
                backgroundSize: steps.length * 100 + "% 100%",
                backgroundPosition: (steps.length > 1 ? index / (steps.length - 1) * 100 : 0) + "% 0",
              }} />
            </span>
          ))}
        </div>
        <Collapse open={open} id={listId} reduced={reduced}>
          <ol>
            {rows.map(({ id, status, last }, index) => (
              <li key={id} data-state={status} aria-current={last ? "step" : undefined}>
                <span className="index-plan-node" aria-hidden="true">
                  {status === "done" ? (
                    <svg viewBox="0 0 12 12" fill="none">
                      <motion.path
                        animate={{ pathLength: 1 }}
                        d="M2.5 6.2 5 8.6l4.5-5"
                        initial={reduced ? false : { pathLength: 0 }}
                        stroke="currentColor"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        strokeWidth="2"
                        transition={{ duration: reduced ? 0 : 0.3, ease: EASE_OUT }}
                      />
                    </svg>
                  ) : status === "failed" ? <X /> : status === "cancelled" ? <Ban /> : index + 1}
                </span>
                {stepLabels[id]}
                {!last && <span className="visually-hidden">，{status === "done" ? "已完成" : "已记录"}</span>}
              </li>
            ))}
          </ol>
        </Collapse>
      </div>
    </MotionConfig>
  );
}

const HEIGHT_SPRING = { type: "spring", duration: 0.35, bounce: 0 } as const;

/**
 * Fit the measured rail as checkpoints arrive and the user changes text size.
 */
function Collapse({
  open,
  reduced,
  id,
  children,
}: {
  open: boolean;
  reduced: boolean;
  id: string;
  children: ReactNode;
}) {
  const inner = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number | "auto">("auto");
  useEffect(() => {
    const el = inner.current;
    if (!el || typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(() => setHeight(el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return (
    <motion.div
      animate={{ height: open ? height : 0, opacity: open ? 1 : 0 }}
      className="index-plan-collapse"
      aria-hidden={!open}
      id={id}
      inert={!open}
      initial={false}
      transition={reduced ? { duration: 0 } : { height: HEIGHT_SPRING, opacity: { duration: 0.2 } }}
    >
      <div ref={inner}>{children}</div>
    </motion.div>
  );
}
