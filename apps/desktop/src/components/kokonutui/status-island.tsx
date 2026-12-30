"use client";

/**
 * @author: @dorianbaffier
 * @description: Status Island
 * @version: 1.0.0
 * @date: 2026-10-15
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { AnimatePresence, MotionConfig, motion, type Transition, useReducedMotion } from "motion/react";
import { ChevronUp, Database } from "lucide-react";
import { forwardRef, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/Button";
import "./status-island.css";

type IslandStatus = "idle" | "running" | "done" | "error";
export interface StatusIslandProps {
  text: string;
  busy: boolean;
  error?: boolean;
  done?: boolean;
  progressLabel?: string;
  expanded?: boolean;
  onClick: () => void;
}

const MORPH: Transition = { type: "spring", duration: 0.45, bounce: 0.18 };
const SWAP: Transition = { duration: 0.22, ease: [0.23, 1, 0.32, 1] };
function TaskIcon({status, reduced}: {status: IslandStatus; reduced: boolean}) {
  if (status === "idle") return <Database aria-hidden="true" />;
  if (status === "done") {
    return (
      <svg
        aria-hidden="true"
        className="size-4 shrink-0 text-emerald-400"
        fill="none"
        viewBox="0 0 16 16"
      >
        <circle cx="8" cy="8" fill="currentColor" opacity="0.18" r="8" />
        <motion.path
          animate={{ pathLength: 1 }}
          d="M4.75 8.25 7 10.5l4.25-4.75"
          initial={reduced ? false : { pathLength: 0 }}
          stroke="currentColor"
          strokeLinecap="round"
          strokeLinejoin="round"
          strokeWidth="1.75"
          transition={{ duration: 0.3, ease: [0.23, 1, 0.32, 1], delay: 0.08 }}
        />
      </svg>
    );
  }
  if (status === "error") {
    return (
      <svg
        aria-hidden="true"
        className="size-4 shrink-0 text-red-400"
        fill="none"
        viewBox="0 0 16 16"
      >
        <circle cx="8" cy="8" fill="currentColor" opacity="0.18" r="8" />
        <path
          d="M8 4.5v4"
          stroke="currentColor"
          strokeLinecap="round"
          strokeWidth="1.75"
        />
        <circle cx="8" cy="11.25" fill="currentColor" r="1" />
      </svg>
    );
  }
  return (
    <svg aria-hidden="true" className="status-ring" fill="none" viewBox="0 0 16 16">
      <circle cx="8" cy="8" r="6" stroke="currentColor" strokeOpacity=".18" strokeWidth="2" />
      <circle cx="8" cy="8" r="6" stroke="currentColor" strokeDasharray="10 28" strokeLinecap="round" strokeWidth="2" />
    </svg>
  );
}

function observeMotion(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-reduce-motion"] });
  return () => observer.disconnect();
}

const appReduced = () => document.documentElement.hasAttribute("data-reduce-motion");

// Keep one stable focus target. The expanded view is the workspace's task dialog.
export const StatusIsland = forwardRef<HTMLButtonElement, StatusIslandProps>(function StatusIsland(
  {text, busy, error, done, progressLabel = "索引更新", expanded, onClick}, ref
) {
  const systemReduced = useReducedMotion();
  const reduced = useSyncExternalStore(observeMotion, appReduced) || !!systemReduced;
  const status = error ? "error" : busy ? "running" : done ? "done" : "idle";
  return (
    <MotionConfig reducedMotion={reduced ? "always" : "user"}>
      <motion.div
        className="status-island"
        data-status={status}
        layout={!reduced}
        initial={false}
        transition={MORPH}
        style={{borderRadius: 16}}
      >
        <Button ref={ref} type="button" aria-label={text}
          aria-haspopup={expanded === undefined ? undefined : "dialog"}
          aria-expanded={expanded} onClick={onClick}>
          <AnimatePresence initial={false} mode="popLayout">
            <motion.span
              aria-hidden="true"
              className="status-line"
              key={status + ":" + text}
              layout={reduced ? false : "position"}
              animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
              exit={reduced ? undefined : { opacity: 0, y: -6, filter: "blur(4px)" }}
              initial={reduced ? false : { opacity: 0, y: 6, filter: "blur(4px)" }}
              transition={reduced ? {duration: 0} : SWAP}
            >
              <TaskIcon status={status} reduced={reduced} />
              <span>{text}</span>
            </motion.span>
          </AnimatePresence>
          {busy && <i className="index-flow" role="progressbar" aria-label={progressLabel} />}
          <ChevronUp aria-hidden="true" />
        </Button>
        <span className="sr-only" aria-live="polite" aria-atomic="true">{text}</span>
      </motion.div>
    </MotionConfig>
  );
});

export default StatusIsland;
