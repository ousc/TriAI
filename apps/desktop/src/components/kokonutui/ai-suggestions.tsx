"use client";

/**
 * @author: @kokonutui
 * @description: AI Suggestions
 * @version: 1.0.0
 * @date: 2026-12-07
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import {
  AnimatePresence,
  LayoutGroup,
  MotionConfig,
  motion,
} from "motion/react";
import {
  type ComponentProps,
  type ReactNode,
  useId,
  useState,
} from "react";
import { cn } from "@/lib/utils";

export interface Suggestion {
  /** The prompt that gets sent. */
  text: string;
  /** A short label for the chip, when the prompt is long. Defaults to `text`. */
  label?: string;
  icon?: ReactNode;
  /** A Tailwind text colour class for the icon, e.g. `text-emerald-600`. */
  tint?: string;
}

export interface AISuggestionsProps
  extends Omit<ComponentProps<"div">, "children"> {
  suggestions: Suggestion[];
  /** Called with the prompt when a chip is picked or the composer sends. */
  onSend?: (text: string) => void;
  /** Shown above the chips in an empty chat. */
  greeting?: string;

  className?: string;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const SPRING = { type: "spring", duration: 0.5, bounce: 0.1 } as const;
const keyOf = (s: Suggestion) => s.text;
export default function AISuggestions({
  suggestions,
  onSend,
  greeting = "想了解哪些代码？",
  className,
  ...props
}: AISuggestionsProps) {
  const group = useId();
  const [hovered, setHovered] = useState<Suggestion | null>(null);
  const send = (prompt: Suggestion) => {
    setHovered(null);
    onSend?.(prompt.text);
  };
  return (
    <MotionConfig reducedMotion="user">
      <LayoutGroup id={group}>
        <div
          {...props}
          className={cn(
            "group/sugg flex w-full flex-col justify-center gap-4",
            className
          )}
        >
            <motion.p
              animate={{ opacity: 1 }}
              className="flex items-center gap-2 font-medium text-[15px] text-zinc-900 dark:text-zinc-100"
              initial={{ opacity: 0 }}
              transition={{ duration: 0.3 }}
            >
              <Orb />
              {greeting}
            </motion.p>
          <Chips
            onHover={setHovered}
            onPick={send}
            suggestions={suggestions}
          />
          <div className="relative h-5 min-w-0"><Ghost text={hovered?.text ?? null} /></div>
        </div>
      </LayoutGroup>
    </MotionConfig>
  );
}

function Ghost({ text }: { text: string | null }) {
  return (
    <AnimatePresence>
      {text ? (
        <motion.span
          animate={{ clipPath: "inset(0 0% 0 0)", opacity: 1 }}
          aria-hidden="true"
          className="pointer-events-none absolute inset-y-0 left-0 flex max-w-full items-center truncate text-[14px] text-zinc-400 dark:text-zinc-500 [@media(pointer:coarse)]:text-base"
          exit={{ opacity: 0, transition: { duration: 0.1 } }}
          initial={{ clipPath: "inset(0 100% 0 0)", opacity: 1 }}
          key={text}
          title={text}
          transition={{ duration: 0.28, ease: EASE_OUT }}
        >
          {text}
        </motion.span>
      ) : null}
    </AnimatePresence>
  );
}
function Chips({
  suggestions,
  onHover,
  onPick,
}: {
  suggestions: Suggestion[];

  onHover: (s: Suggestion | null) => void;
  onPick: (s: Suggestion, from: string) => void;
}) {
  return (
    <ul
      aria-label="推荐问题"
      className="m-0 p-0 flex min-h-8 flex-wrap gap-2"
      onPointerLeave={() => onHover(null)}
    >
      <AnimatePresence mode="popLayout">
        {suggestions.map((suggestion, i) => {
          const key = keyOf(suggestion);
          return (
            <motion.li
              animate={{
                opacity: 1,
                transform: "translateY(0px)",
                filter: "blur(0px)",
              }}
              className="list-none"
              exit={{
                opacity: 0,
                filter: "blur(2px)",
                transition: { duration: 0.15 },
              }}
              initial={{
                opacity: 0,
                transform: "translateY(6px)",
                filter: "blur(2px)",
              }}
              key={key}
              transition={{
                duration: 0.3,
                ease: EASE_OUT,
                delay: i * 0.05,
              }}
            >
              <motion.button
                className={cn(
                  "flex h-8 items-center gap-1.5 rounded-full bg-white px-3 text-[13px] text-zinc-700 outline-hidden ring-1 ring-black/[0.07]",
                  "shadow-[0_1px_2px_rgb(0_0_0/0.05)] transition-[background-color,color,box-shadow] duration-150 hover:text-zinc-950 hover:ring-black/[0.14] focus-visible:ring-2 focus-visible:ring-violet-500/50",
                  "dark:bg-white/[0.04] dark:text-zinc-300 dark:shadow-[inset_0_1px_0_rgb(255_255_255/0.05)] dark:ring-white/[0.08] dark:hover:bg-white/[0.07] dark:hover:text-white dark:hover:ring-white/[0.16]"
                )}
                layoutId={`chip-${key}`}
                onBlur={() => onHover(null)}
                onClick={() => onPick(suggestion, key)}
                onFocus={() => onHover(suggestion)}
                onPointerEnter={(e) => {
                  if (e.pointerType === "mouse") {
                    onHover(suggestion);
                  }
                }}
                style={{ borderRadius: 999 }}
                transition={SPRING}
                type="button"
              >
                {suggestion.icon ? (
                  <span
                    aria-hidden="true"
                    className={cn(
                      "flex size-3.5 items-center justify-center [&_svg]:size-3.5",
                      suggestion.tint ?? "text-zinc-500 dark:text-zinc-400"
                    )}
                  >
                    {suggestion.icon}
                  </span>
                ) : null}
                {suggestion.label ?? suggestion.text}
              </motion.button>
            </motion.li>
          );
        })}
      </AnimatePresence>
    </ul>
  );
}
/** A small ring of colour; it turns while a reply is on its way. */
function Orb({ spinning = false }: { spinning?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className="relative inline-block size-4 align-middle"
    >
      <motion.span
        animate={spinning ? { rotate: 360 } : { rotate: 0 }}
        className="absolute inset-0 rounded-full bg-[conic-gradient(from_0deg,#a78bfa,#f472b6,#38bdf8,#34d399,#a78bfa)] [mask:radial-gradient(circle,transparent_52%,#000_56%)]"
        transition={
          spinning
            ? {
                duration: 1.4,
                ease: "linear",
                repeat: Number.POSITIVE_INFINITY,
              }
            : { duration: 0 }
        }
      />
    </span>
  );
}
