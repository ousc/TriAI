"use client";

/**
 * @author: @kokonutui
 * @description: Empty State
 * @version: 1.0.0
 * @date: 2026-11-08
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Plus } from "lucide-react";
import {
  LayoutGroup,
  MotionConfig,
  motion,
} from "motion/react";
import { type ComponentProps, useId, useState } from "react";
import { cn } from "@/lib/utils";

export interface EmptyStateProps
  extends Omit<ComponentProps<"div">, "children" | "title"> {
  title?: string;
  description?: string;
  onAdd?: () => void;
  className?: string;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const MORPH = { type: "spring", stiffness: 380, damping: 34 } as const;

export default function EmptyState({
  title = "暂无仓库",
  description = "",
  onAdd,
  className,
  ...props
}: EmptyStateProps) {
  const uid = useId(); const [primed,setPrimed] = useState(false);
  // Hovering the main button lifts the card that's about to be made.
  const morphId = `${uid}-card`;

  return (
    <MotionConfig reducedMotion="user">
      <LayoutGroup id={uid}>
        <div
          {...props}
          className={cn(
            "flex min-h-[380px] w-full max-w-md flex-col overflow-hidden rounded-[24px] border border-zinc-200 bg-white text-zinc-900 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-100",
            "mx-auto", className
          )}
        >
          <div className="relative flex flex-1 flex-col">
              <div className="flex flex-1 flex-col items-center justify-center px-8 py-8 text-center">
                <Drawing morphId={morphId} primed={primed} />
                <motion.div
                  animate="shown"
                  initial="hidden"
                  transition={{ staggerChildren: 0.05, delayChildren: 0.1 }}
                >
                  <motion.p
                    className="mt-6 font-semibold text-[17px] tracking-tight"
                    variants={REVEAL}
                  >
                    {title}
                  </motion.p>
                  <motion.p
                    className="mx-auto mt-1 max-w-[260px] text-[13.5px] text-zinc-500 leading-snug dark:text-zinc-400"
                    variants={REVEAL}
                  >
                    {description}
                  </motion.p>
                  <motion.div
                    className="mt-5 flex items-center justify-center gap-2"
                    variants={REVEAL}
                  >
                    {onAdd && <button
                      className="flex h-9 items-center gap-1.5 rounded-full bg-zinc-900 px-4 font-medium text-[13px] text-white outline-hidden transition-colors duration-150 hover:bg-zinc-800 focus-visible:ring-2 focus-visible:ring-zinc-400/50 active:bg-zinc-700 dark:bg-white dark:text-zinc-900 dark:active:bg-zinc-300 dark:hover:bg-zinc-200"
                      onBlur={() => setPrimed(false)}
                      onClick={onAdd}
                      onFocus={() => setPrimed(true)}
                      onPointerEnter={(event) => {
                        if (event.pointerType === "mouse") {
                          setPrimed(true);
                        }
                      }}
                      onPointerLeave={() => setPrimed(false)}
                      type="button"
                    >
                      <Plus aria-hidden="true" className="size-4" />
                      添加仓库
                    </button>}
                  </motion.div>
                </motion.div>
              </div>
          </div>
        </div>
      </LayoutGroup>
    </MotionConfig>
  );
}

const REVEAL = {
  hidden: { opacity: 0, y: 6, filter: "blur(2px)" },
  shown: {
    opacity: 1,
    y: 0,
    filter: "blur(0px)",
    transition: { duration: 0.3, ease: EASE_OUT },
  },
};

/** Two blank cards fanned behind the one you're about to make. */
function Drawing({ morphId, primed }: { morphId: string; primed: boolean }) {
  const spread = primed ? 1.35 : 1;
  return (
    <div className="relative h-[92px] w-[150px]">
      {[-1, 1].map((side) => (
        <motion.div
          animate={{
            rotate: side * 7.5 * spread,
            x: side * 22 * spread,
            y: 6,
          }}
          className="absolute inset-x-4 top-2 h-[76px] rounded-2xl border border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-900"
          initial={{ rotate: 0, x: 0, y: 0 }}
          key={side}
          transition={MORPH}
        />
      ))}
      <motion.div
        animate={{ y: primed ? -5 : 0 }}
        className="absolute inset-x-4 top-0 flex h-[80px] flex-col justify-between border border-zinc-300 border-dashed bg-white p-3 shadow-[0_8px_24px_-12px_rgba(0,0,0,0.25)] dark:border-zinc-700 dark:bg-zinc-950"
        layoutId={morphId}
        style={{ borderRadius: 16 }}
        transition={MORPH}
      >
        <span
          className="flex size-7 items-center justify-center rounded-lg text-white"
          style={{ background: "linear-gradient(135deg, #8b5cf6, #ec4899)" }}
        >
          <Plus aria-hidden="true" className="size-4" />
        </span>
        <span className="flex flex-col gap-1.5">
          <span className="h-1.5 w-14 rounded-full bg-zinc-200 dark:bg-zinc-800" />
          <span className="h-1.5 w-9 rounded-full bg-zinc-100 dark:bg-zinc-900" />
        </span>
      </motion.div>
    </div>
  );
}
