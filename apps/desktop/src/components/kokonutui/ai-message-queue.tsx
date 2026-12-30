"use client";

/**
 * @author: @kokonutui
 * @description: AI Message Queue
 * @version: 1.1.0
 * @date: 2026-10-21
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import {
  ArrowUp,
  GripVertical,
  ListPlus,
  Square,
  X,
} from "lucide-react";
import {
  AnimatePresence,
  motion,
  Reorder,
  useDragControls,
} from "motion/react";
import { cn } from "@/lib/utils";

export interface QueuedMessage {
  id: string;
  text: string;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
export function ComposerAction({
  mode,
  draft,
  onSend,
  onStop,
}: {
  mode: "stop" | "queue" | "send";
  draft: string;
  onSend: () => void;
  onStop: () => void;
}) {
  const swap = {
    initial: { opacity: 0, filter: "blur(2px)" },
    animate: { opacity: 1, filter: "blur(0px)" },
    exit: { opacity: 0, filter: "blur(2px)" },
    transition: { duration: 0.14, ease: EASE_OUT },
  };
  // The wrapper fades, so the button's own disabled opacity still shows.
  return (
    <AnimatePresence initial={false} mode="popLayout">
      <motion.span className="flex shrink-0" key={mode} {...swap}>
        {mode === "stop" ? (
          <button
            aria-label="停止回复"
            className="flex size-8 shrink-0 items-center justify-center rounded-full bg-zinc-200 text-zinc-700 transition-colors duration-150 hover:bg-zinc-300 active:bg-zinc-400/70 dark:bg-zinc-700 dark:text-zinc-200 dark:active:bg-zinc-500 dark:hover:bg-zinc-600"
            onClick={onStop}
            type="button"
          >
            <Square className="size-3 fill-current" />
          </button>
        ) : (
          <button
            aria-label={mode === "queue" ? "加入队列" : "发送消息"}
            className="flex h-8 shrink-0 items-center gap-1.5 rounded-full bg-zinc-900 px-2.5 font-medium text-[12px] text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.14),0_1px_2px_rgb(0_0_0/0.16)] transition-[background-color,opacity] duration-150 hover:bg-zinc-800 active:bg-zinc-700 disabled:opacity-30 dark:bg-white dark:text-zinc-900 dark:active:bg-zinc-300 dark:hover:bg-zinc-200"
            disabled={!draft.trim()}
            onClick={onSend}
            type="button"
          >
            {mode === "queue" ? (
              <>
                <ListPlus aria-hidden="true" className="size-3.5" />
                排队
              </>
            ) : (
              <ArrowUp aria-hidden="true" className="size-3.5" />
            )}
          </button>
        )}
      </motion.span>
    </AnimatePresence>
  );
}

export default function AIMessageQueue({
  queue,
  onReorder,
  onRemove,
  onClear,
}: {
  queue: QueuedMessage[];
  onReorder: (queue: QueuedMessage[]) => void;
  onRemove: (id: string) => void;
  onClear: () => void;
}) {
  const move = (index: number, by: number) => {
    const to = index + by;
    if (to < 0 || to >= queue.length) {
      return;
    }
    const next = [...queue];
    const [item] = next.splice(index, 1);
    next.splice(to, 0, item);
    onReorder(next);
  };

  return (
    <AnimatePresence initial={false}>
      {queue.length > 0 && (
        <motion.div
          animate={{ height: "auto", opacity: 1 }}
          className="mx-3 shrink-0 overflow-hidden rounded-2xl bg-white"
          exit={{ height: 0, opacity: 0 }}
          initial={{ height: 0, opacity: 0 }}
          transition={{ duration: 0.25, ease: EASE_OUT }}
        >
          <div className="border-black/[0.06] border-b px-1.5 pt-1.5 pb-1 dark:border-white/[0.08]">
            <div className="flex h-6 items-center gap-2 px-1.5 text-[11px] text-zinc-500 dark:text-zinc-400">
              <span>
                待发送
                <span className="ml-1 tabular-nums">{queue.length}</span>
              </span>
              <button
                className="ml-auto rounded-full px-1 transition-colors duration-100 hover:bg-zinc-900/[0.06] hover:text-zinc-800 dark:hover:bg-white/10 dark:hover:text-zinc-100"
                onClick={onClear}
                type="button"
              >
                取消全部
              </button>
            </div>
            <Reorder.Group
              axis="y"
              className="m-0 max-h-32 overflow-y-auto space-y-0.5 p-0" layoutScroll
              onReorder={onReorder}
              values={queue}
            >
              <AnimatePresence initial={false}>
                {queue.map((message, index) => (
                  <QueueRow
                    index={index}
                    key={message.id}
                    message={message}
                    onMove={(by) => move(index, by)}
                    onRemove={() => onRemove(message.id)}
                  />
                ))}
              </AnimatePresence>
            </Reorder.Group>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function QueueRow({
  message,
  index,
  onMove,
  onRemove,
}: {
  message: QueuedMessage;
  index: number;
  onMove: (by: number) => void;
  onRemove: () => void;
}) {
  const controls = useDragControls();
  const icon =
    "relative after:absolute after:-inset-x-0.5 after:-inset-y-1 after:content-[''] flex size-6 shrink-0 items-center justify-center rounded-full text-zinc-500 outline-hidden transition-colors duration-100 hover:bg-zinc-900/[0.06] hover:text-zinc-800 focus-visible:bg-zinc-900/[0.06] active:bg-zinc-900/[0.1] dark:active:bg-white/15 focus-visible:text-zinc-800 dark:text-zinc-400 dark:focus-visible:bg-white/10 dark:focus-visible:text-zinc-100 dark:hover:bg-white/10 dark:hover:text-zinc-100";

  return (
    <Reorder.Item
      animate={{ opacity: 1, y: 0 }}
      className="group/row relative flex h-8 items-center gap-1 overflow-hidden rounded-xl bg-white pr-1 pl-0.5 ring-1 ring-black/[0.05] dark:bg-zinc-900 dark:ring-white/[0.06]"
      dragControls={controls}
      dragListener={false}
      exit={{ opacity: 0, y: -6, transition: { duration: 0.15 } }}
      initial={{ opacity: 0, y: 8 }}
      transition={{ duration: 0.22, ease: EASE_OUT }}
      value={message}
      whileDrag={{
        boxShadow: "0 8px 20px -8px rgb(0 0 0 / 0.25)",
        zIndex: 10,
      }}
    >
      <button
        aria-label={`移动“${message.text}”，用方向键调整顺序`}
        className={cn(icon, "cursor-grab touch-none active:cursor-grabbing")}
        onKeyDown={(event) => {
          if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            onMove(event.key === "ArrowUp" ? -1 : 1);
          }
        }}
        onPointerDown={(event) => controls.start(event)}
        type="button"
      >
        <GripVertical className="size-3.5" />
      </button>
      <span className="w-3.5 shrink-0 text-center text-[11px] text-zinc-500 tabular-nums dark:text-zinc-400">
        {index + 1}
      </span>
        <p
          className="min-w-0 flex-1 truncate px-1.5 text-[12px] text-zinc-700 dark:text-zinc-200"
          title={message.text}
        >
          {message.text}
        </p>
      <div className="flex shrink-0 items-center opacity-100 transition-opacity duration-150 [@media(hover:hover)]:opacity-0 [@media(hover:hover)]:focus-within:opacity-100 [@media(hover:hover)]:group-hover/row:opacity-100">
        <button
          aria-label="取消发送"
          className={icon}
          onClick={onRemove}
          type="button"
        >
          <X className="size-3.5" />
        </button>
      </div>
    </Reorder.Item>
  );
}
