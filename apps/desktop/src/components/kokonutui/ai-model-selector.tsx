"use client";

/**
 * @author: @kokonutui
 * @description: AI Model Selector
 * @version: 1.0.0
 * @date: 2026-10-15
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { ChevronDown } from "lucide-react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import {
  type ComponentProps,
  type ReactNode,
  useEffect,
  useId,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/Button";
import { cn } from "@/lib/utils";

export interface ModelOption {
  id: string;
  name: string;
  description?: string;
  icon: ReactNode;
}

interface AIModelSelectorProps extends Omit<ComponentProps<"div">, "children" | "onChange"> {
  models: ModelOption[];
  value: string;
  onValueChange: (id: string) => void;
  disabled?: boolean;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;

export default function AIModelSelector({
  models, value, onValueChange, disabled, className, ref, ...props
}: AIModelSelectorProps) {
  const model = models.find((item) => item.id === value) ?? models[0];
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useImperativeHandle(ref, () => rootRef.current as HTMLDivElement, []);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const optionRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const panelId = useId();
  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const onPointer = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        // Only pull focus back when it was in the panel; Escape pressed
        // elsewhere on the page just closes it.
        if (rootRef.current?.contains(document.activeElement)) {
          triggerRef.current?.focus();
        }
        setOpen(false);
      }
    };
    document.addEventListener("pointerdown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  // Up and Down move through the models, without switching the live session until confirmed.
  const onOptionKey = (event: React.KeyboardEvent, index: number) => {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : undefined;
    if (step === undefined) {
      return;
    }
    event.preventDefault();
    const next = (index + step + models.length) % models.length;
    optionRefs.current[next]?.focus();
  };

  return (
    <MotionConfig reducedMotion={document.documentElement.hasAttribute("data-reduce-motion")?"always":"user"}>
      <div
        {...props}
        className={cn("w-fit max-w-full", className)}
        onBlur={event => {
          if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
        }}
        ref={rootRef}
      >
        <div className="relative flex h-11 items-center rounded-full bg-black/5 px-1.5 dark:bg-white/5">
          <Button
            aria-controls={panelId}
            aria-expanded={open}
            disabled={disabled}
            aria-label={`对话助手 · ${model.name}`}
            className={cn(
              "flex h-8 items-center gap-2 rounded-full px-2.5 text-xs text-zinc-700 outline-hidden transition-colors duration-150 hover:bg-black/5 focus-visible:ring-2 focus-visible:ring-zinc-400/50 dark:text-zinc-200 dark:hover:bg-white/10",
              open && "bg-black/5 dark:bg-white/10"
            )}
            onClick={() => setOpen((current) => !current)}
            ref={triggerRef}
            type="button"
          >
            <span className="flex size-3.5 shrink-0 items-center justify-center [&_svg]:size-3.5">
              {model.icon}
            </span>
            <span className="font-medium">{model.name}</span>
            <ChevronDown
              aria-hidden="true"
              className={cn(
                "size-3 text-zinc-400 transition-transform duration-200 ease-[cubic-bezier(0.23,1,0.32,1)]",
                open && "rotate-180"
              )}
            />
          </Button>
          {/* Keep the panel after its trigger for Tab navigation. */}
          <AnimatePresence>
            {open && (
              <motion.div
                animate={{ opacity: 1, scale: 1, y: 0 }}
                className="absolute top-full left-0 z-40 mt-1 w-56 max-w-[calc(100vw-2rem)] origin-top-left rounded-2xl bg-white p-1 shadow-[0_8px_24px_-8px_rgb(0_0_0/0.18)] ring-1 ring-black/10 dark:bg-zinc-900 dark:ring-white/10"
                exit={{
                  opacity: 0,
                  scale: 0.97,
                  y: 4,
                  transition: { duration: 0.12, ease: EASE_OUT },
                }}
                id={panelId}
                initial={{ opacity: 0, scale: 0.97, y: 4 }}
                transition={{ duration: 0.16, ease: EASE_OUT }}
              >
                <div aria-label="对话助手" role="radiogroup">
                  {models.map((option, index) => {
                    const selected = option.id === model.id;
                    return (
                      // biome-ignore lint/a11y/useSemanticElements: a two-line option with a check doesn't fit a native radio input
                      <Button
                        aria-checked={selected}
                        className="flex w-full items-center gap-3 rounded-xl px-2.5 py-2 text-left outline-hidden transition-colors duration-150 hover:bg-zinc-100 focus-visible:bg-zinc-100 dark:focus-visible:bg-white/5 dark:hover:bg-white/5"
                        key={option.id}
                        disabled={disabled}
                        onClick={() => {
                          setOpen(false);
                          triggerRef.current?.focus();
                          onValueChange(option.id);
                        }}
                        onKeyDown={(event) => onOptionKey(event, index)}
                        ref={(node) => {
                          optionRefs.current[index] = node;
                        }}
                        role="radio"
                        tabIndex={selected ? 0 : -1}
                        type="button"
                      >
                        <span className="flex size-4 shrink-0 items-center justify-center self-start pt-1 [&>*]:size-3.5">
                          {option.icon}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block text-sm text-zinc-900 dark:text-zinc-100">
                            {option.name}
                          </span>
                          {option.description && (
                            <span
                              className="block truncate text-xs text-zinc-500 dark:text-zinc-400"
                              title={option.description}
                            >
                              {option.description}
                            </span>
                          )}
                        </span>
                        <span className="flex size-4 shrink-0 items-center justify-center">
                          {selected && (
                            <svg
                              aria-hidden="true"
                              className="size-4 text-zinc-900 dark:text-zinc-100"
                              fill="none"
                              viewBox="0 0 16 16"
                            >
                              <motion.path
                                animate={{ pathLength: 1 }}
                                d="M3.5 8.5 6.5 11.5 12.5 4.5"
                                initial={{ pathLength: 0 }}
                                stroke="currentColor"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                                strokeWidth={1.75}
                                transition={{ duration: 0.22, ease: EASE_OUT }}
                              />
                            </svg>
                          )}
                        </span>
                      </Button>
                    );
                  })}
                </div>

              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </div>
    </MotionConfig>
  );
}
