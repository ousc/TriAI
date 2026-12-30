"use client";

/**
 * @author: @kokonutui
 * @description: AI Chat
 * @version: 1.0.0
 * @date: 2026-12-07
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import {
  ArrowDown,
  ArrowUp,
  Check,
  Copy,
  RotateCcw,
} from "lucide-react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import {
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "@/preview/ui/button";
import { Textarea } from "@/preview/ui/textarea";
import AILoadingState from "./ai-loading";
import { ComposerAction } from "./ai-message-queue";
import { cn } from "@/lib/utils";

export interface ChatMessage {
  /** Stable across renders, e.g. the AI SDK message id. */
  id: string;
  role: "user" | "assistant";
  bubble?: ReactNode;
  tools?: readonly string[];
  /**
   * The message's text. For AI SDK messages, join the text parts. Replies are
   * drawn from Markdown: paragraphs, headings, lists, quotes, code and links.
   */
  text: string;
}

/** The AI SDK's `useChat` status, so it can be passed straight in. */
export type ChatStatus = "ready" | "submitted" | "streaming" | "error";


export interface AIChatProps extends Omit<ComponentProps<"div">, "children"> {
  messages: ChatMessage[];
  draft?: { prompt: string };
  draftRef?: { current: string };
  empty?: ReactNode;
  controls?: ReactNode;
  attached?: boolean;
  queue?: ReactNode;
  prefixAction?: { token: string; label: string; icon: ReactNode };
  renderReply: (message: ChatMessage) => ReactNode;
  /** Where the latest reply is. Defaults to "ready". */
  status?: ChatStatus;
  /** Called with the text when the person sends a message. */
  onSend: (text: string) => void;
  /** Called when Stop is pressed while a reply streams. */
  onStop: () => void;
  /** Called with a reply's id when Retry is pressed under it. */
  onRetry?: (id: string) => void;
  placeholder?: string;
  className?: string;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const AT_BOTTOM = 8;
const PAD = 16;
/** A message's turns: each starts with a person's message. */
function toTurns(messages: ChatMessage[]) {
  const turns: ChatMessage[][] = [];
  for (const message of messages) {
    const last = turns.at(-1);
    if (message.role === "user" || !last) {
      turns.push([message]);
    } else {
      last.push(message);
    }
  }
  return turns;
}

/**
 * Whether the bottom of the thread is in view, kept up to date as the
 * person scrolls and as the reply grows under them.
 */
function useAtBottom(
  viewport: React.RefObject<HTMLDivElement | null>,
  content: React.RefObject<HTMLDivElement | null>
) {
  const [atBottom, setAtBottom] = useState(true);
  const check = useCallback(() => {
    const el = viewport.current;
    if (el) {
      setAtBottom(
        el.scrollHeight - el.scrollTop - el.clientHeight <= AT_BOTTOM
      );
    }
  }, [viewport]);

  useEffect(() => {
    const el = content.current;
    if (!el) {
      return;
    }
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(check);
    observer.observe(el);
    return () => observer.disconnect();
  }, [content, check]);

  return { atBottom, check };
}

/** The viewport's inner height, so the newest turn can fill it. */
function useViewportHeight(viewport: React.RefObject<HTMLDivElement | null>) {
  const [height, setHeight] = useState(0);
  useEffect(() => {
    const el = viewport.current;
    if (!el) {
      return;
    }
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => setHeight(el.clientHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, [viewport]);
  return height;
}

const smooth = (): ScrollBehavior =>
  window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches
    ? "auto"
    : "smooth";

export default function AIChat({
  messages, draft, draftRef, empty, controls, attached, queue, renderReply, prefixAction,
  status = "ready",
  onSend,
  onStop,
  onRetry: retry,
  placeholder = "询问知识库",
  className,
  ...props
}: AIChatProps) {
  const responding = status === "submitted" || status === "streaming";

  const viewport = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const lastTurn = useRef<HTMLDivElement>(null);
  const { atBottom, check } = useAtBottom(viewport, content);
  const viewportHeight = useViewportHeight(viewport);

  // The turn the person started here. It is given the viewport's height and
  // scrolled to the top, so the reply streams into space that is already
  // there and nothing under the person's eyes moves.
  const turns = toTurns(messages);
  const lastUser = turns.at(-1)?.[0];
  const [pinned, setPinned] = useState<string | null>(null);
  const seen = useRef(lastUser?.id);

  useLayoutEffect(() => {
    const el = viewport.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, []);

  useLayoutEffect(() => {
    if (!lastUser || lastUser.id === seen.current) {
      return;
    }
    seen.current = lastUser.id;
    if (lastUser.role === "user") {
      setPinned(lastUser.id);
    }
  }, [lastUser]);

  useLayoutEffect(() => {
    const el = viewport.current;
    const turn = lastTurn.current;
    if (!(pinned && el && turn)) {
      return;
    }
    el.scrollTo?.({ top: turn.offsetTop - PAD, behavior: smooth() });
  }, [pinned]);

  const toBottom = () => {
    const el = viewport.current;
    follow.current = true;
    el?.scrollTo?.({ top: el.scrollHeight, behavior: smooth() });
  };


  const lastReply = messages.at(-1);
  const follow = useRef(true)
  useLayoutEffect(()=>{
    const area=viewport.current
    if(!area)return
    const wheel=(event:WheelEvent)=>{follow.current=event.deltaY>=0 && area.scrollHeight-area.clientHeight-area.scrollTop<90}
    const touch=()=>{follow.current=false}
    area.addEventListener('wheel',wheel,{passive:true})
    area.addEventListener('touchstart',touch,{passive:true})
    return ()=>{area.removeEventListener('wheel',wheel);area.removeEventListener('touchstart',touch)}
  },[])
  useLayoutEffect(()=>{follow.current=true},[lastUser?.id])
  useLayoutEffect(()=>{
    if (!follow.current || lastReply?.role !== "assistant") return
    const frame = requestAnimationFrame(() => {
      const area = viewport.current
      if (!area || !follow.current || area.scrollHeight <= area.clientHeight) return
      area.scrollTop = area.scrollHeight
    })
    return () => cancelAnimationFrame(frame)
  }, [lastReply?.text, lastReply?.tools?.length, lastReply?.id, status])
  const streamingId =
    status === "streaming" && lastReply?.role === "assistant"
      ? lastReply.id
      : null;
  const waiting = status === "submitted" && lastReply?.role === "user";

  return (
    <MotionConfig reducedMotion="user">
      <div
        data-state={status}
        data-empty={!messages.length || undefined}
        {...props}
        className={cn(
          "relative flex h-full w-full min-h-0 flex-col overflow-hidden",
          className
        )}
      >
        <div className="relative flex min-h-0 flex-1 flex-col">
          <div
            className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain [mask-image:linear-gradient(to_bottom,black_calc(100%-20px),transparent)] [scrollbar-width:thin]"
            onScroll={check}
            ref={viewport}
          >
            <div className="flex flex-col gap-6 px-4 pt-4 pb-6" ref={content}>
              {!messages.length && empty}
              {turns.map((turn, i) => {
                const isLast = i === turns.length - 1;
                const fill =
                  isLast && pinned === turn[0].id && viewportHeight > 0;
                return (
                  <div
                    className="flex flex-col gap-4"
                    key={turn[0].id}
                    ref={isLast ? lastTurn : undefined}
                    style={
                      fill
                        ? { minHeight: viewportHeight - PAD - 24 }
                        : undefined
                    }
                  >
                    {turn.map((message) =>
                      message.role === "user" ? (
                        <UserBubble
                          fresh={pinned === message.id}
                          key={message.id}
                          text={message.bubble || message.text}
                        />
                      ) : (
                        <Reply
                          isLatest={message.id === lastReply?.id}
                          key={message.id}
                          message={message}
                          renderReply={renderReply}
                          onRetry={
                            responding || message.id !== lastReply?.id
                              ? undefined
                              : retry
                          }
                          streaming={message.id === streamingId}
                        />
                      )
                    )}
                    {isLast && waiting ? <AILoadingState /> : null}
                    {isLast && status === "error" ? (
                      <p className="flex items-center gap-2 text-[13px] text-rose-600 dark:text-rose-400">
                        回复失败
                        {lastReply && retry ? (
                          <Button
                            className="rounded-full px-2 py-0.5 font-medium underline-offset-2 outline-hidden hover:underline focus-visible:ring-2 focus-visible:ring-rose-500/40"
                            onClick={() => retry(lastReply.id)}
                            type="button"
                          >
                            重试
                          </Button>
                        ) : null}
                      </p>
                    ) : null}
                  </div>
                );
              })}
            </div>
          </div>

          <JumpPill
            onClick={toBottom}
            show={!atBottom}
            streaming={streamingId !== null}
          />
        </div>

        {queue}
        <Composer
          controls={controls} attached={attached} queueEnabled={queue !== undefined}
          draft={draft}
          draftRef={draftRef}
          prefixAction={prefixAction}
          onSend={onSend}
          onStop={onStop}
          placeholder={placeholder}
          responding={responding}
        />
        <p aria-live="polite" className="sr-only">
          {streamingId && lastReply?.text ? "正在回复" : ""}
        </p>
      </div>
    </MotionConfig>
  );
}

function UserBubble({ text, fresh }: { text: ReactNode; fresh: boolean }) {
  return (
    <motion.div
      animate={{ opacity: 1, transform: "translateY(0px)" }}
      className="max-w-[85%] self-end whitespace-pre-wrap text-pretty break-words rounded-[20px] rounded-br-md bg-gradient-to-b from-zinc-50 to-zinc-100 px-3.5 py-2 text-[14px] text-zinc-800 leading-snug shadow-[inset_0_1px_0_rgb(255_255_255),0_1px_2px_rgb(0_0_0/0.04)] ring-1 ring-black/[0.05] dark:from-zinc-800 dark:to-zinc-800/80 dark:text-zinc-100 dark:shadow-[inset_0_1px_0_rgb(255_255_255/0.06)] dark:ring-white/[0.06]"
      initial={fresh ? { opacity: 0, transform: "translateY(8px)" } : false}
      transition={{ duration: 0.25, ease: EASE_OUT }}
    >
      {text}
    </motion.div>
  );
}

function Cursor() {
  return (
    <motion.span
      animate={{ opacity: [1, 0.45, 1] }}
      aria-hidden="true"
      className="ml-1 inline-block size-2 translate-y-[-1px] rounded-full bg-gradient-to-br from-indigo-400 to-fuchsia-500 align-middle shadow-[0_0_8px_rgb(139_92_246/0.6)]"
      transition={{
        duration: 1,
        ease: "easeInOut",
        repeat: Number.POSITIVE_INFINITY,
      }}
    />
  );
}

function Reply({
  message, renderReply,
  streaming,
  isLatest,
  onRetry,
}: {
  message: ChatMessage;
  renderReply: AIChatProps["renderReply"];
  streaming: boolean;
  isLatest: boolean;
  onRetry?: (id: string) => void;
}) {
  return (
    <div className="group/reply flex flex-col gap-1.5">
      <div className="flex flex-col gap-3 text-pretty break-words text-[15px] text-zinc-800 leading-7 dark:text-zinc-200">
        {renderReply(message)}
        {streaming && (message.text ? <Cursor /> : message.tools?.length ? null : <AILoadingState />)}
      </div>
      <AnimatePresence initial={false}>
        {streaming ? null : (
          <motion.div
            animate={{ opacity: 1 }}
            initial={{ opacity: 0 }}
            transition={{ duration: 0.2, delay: 0.1 }}
          >
            <Actions
              alwaysShown={isLatest}
              id={message.id}
              onRetry={onRetry}
              text={message.text}
            />
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

const iconButton = cn(
  "group/tip relative flex size-7 items-center justify-center rounded-full text-zinc-500 outline-hidden",
  "transition-[background-color,color] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)]",
  "hover:bg-zinc-100 hover:text-zinc-700 focus-visible:ring-2 focus-visible:ring-indigo-500/40",
  "disabled:pointer-events-none disabled:opacity-40",
  "dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
);

/** A small label that shows after a beat when the pointer rests on a button. */
function Tip({ children }: { children: string }) {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute bottom-full left-1/2 mb-1.5 -translate-x-1/2 translate-y-0.5 whitespace-nowrap rounded-md bg-zinc-900 px-1.5 py-0.5 text-[11px] text-white opacity-0 shadow-[0_4px_12px_rgb(0_0_0/0.15)] transition-[opacity,translate] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] dark:bg-zinc-100 dark:text-zinc-900 [@media(hover:hover)]:group-hover/tip:translate-y-0 [@media(hover:hover)]:group-hover/tip:opacity-100 [@media(hover:hover)]:group-hover/tip:delay-300"
    >
      {children}
    </span>
  );
}

const face =
  "absolute inset-0 flex items-center justify-center transition-[opacity,filter] duration-200 ease-[cubic-bezier(0.23,1,0.32,1)]";

/** Two icons in one slot that crossfade, so the button reads as one control. */
function Swap({
  on,
  off,
  active,
}: {
  on: ReactNode;
  off: ReactNode;
  active: boolean;
}) {
  return (
    <>
      <span
        aria-hidden="true"
        className={cn(face, active ? "opacity-0 blur-[2px]" : "opacity-100")}
      >
        {off}
      </span>
      <span
        aria-hidden="true"
        className={cn(face, active ? "opacity-100" : "opacity-0 blur-[2px]")}
      >
        {on}
      </span>
    </>
  );
}

function Actions({
  id,
  text,
  alwaysShown,
  onRetry,
}: {
  id: string;
  text: string;
  alwaysShown: boolean;
  onRetry?: (id: string) => void;
}) {
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (!copied) {
      return;
    }
    const reset = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(reset);
  }, [copied]);

  return (
    <div
      className={cn(
        "-ml-1.5 flex items-center gap-0.5 transition-opacity duration-150",
        // Older replies keep their row out of the way until hovered.
        !alwaysShown &&
          "[@media(hover:hover)]:opacity-0 [@media(hover:hover)]:focus-within:opacity-100 [@media(hover:hover)]:group-hover/reply:opacity-100"
      )}
    >
      <Button
        disabled={!text} aria-label={copied ? "已复制" : "复制回复"}
        variant="ghost" size="icon-sm" className={iconButton}
        onClick={() => {
          navigator.clipboard?.writeText(text).then(
            () => setCopied(true),
            () => undefined
          );
        }}
        type="button"
      >
        <Swap
          active={copied}
          off={<Copy className="size-3.5" />}
          on={
            <Check
              className="size-3.5 text-indigo-600 dark:text-indigo-400"
              strokeWidth={2.5}
            />
          }
        />
        <Tip>复制</Tip>
      </Button>
      <Button
        aria-label="重试"
        variant="ghost" size="icon-sm" className={iconButton}
        hidden={!onRetry} disabled={!onRetry}
        onClick={() => onRetry?.(id)}
        type="button"
      >
        <RotateCcw className="size-3.5" />
        <Tip>重试</Tip>
      </Button>
      <AnimatePresence>
        {copied ? (
          <motion.span
            animate={{ opacity: 1, filter: "blur(0px)" }}
            className="pl-1 text-[12px] text-zinc-500 dark:text-zinc-400"
            exit={{ opacity: 0, filter: "blur(2px)" }}
            initial={{ opacity: 0, filter: "blur(2px)" }}
            transition={{ duration: 0.18 }}
          >
            已复制
          </motion.span>
        ) : null}
      </AnimatePresence>
    </div>
  );
}

/**
 * Shown when the person is not at the bottom. While a reply is still being
 * written below the fold it widens to say so.
 */
function JumpPill({
  show,
  streaming,
  onClick,
}: {
  show: boolean;
  streaming: boolean;
  onClick: () => void;
}) {
  return (
    <div className="pointer-events-none absolute inset-x-0 bottom-3 flex justify-center">
      <AnimatePresence>
        {show ? (
          <motion.button
            animate={{ opacity: 1, transform: "translateY(0px) scale(1)" }}
            aria-label={streaming ? "跳至新回复" : "回到底部"}
            className={cn(
              "pointer-events-auto flex h-8 items-center gap-1.5 overflow-hidden rounded-full bg-white px-2 text-[12.5px] text-zinc-700 outline-hidden",
              "shadow-[0_1px_2px_rgb(0_0_0/0.06),0_6px_16px_-6px_rgb(0_0_0/0.18)] ring-1 ring-black/[0.08]",
              "transition-colors duration-150 hover:text-zinc-950 focus-visible:ring-2 focus-visible:ring-indigo-500/50",
              "dark:bg-zinc-800 dark:text-zinc-200 dark:ring-white/10 dark:hover:text-white"
            )}
            exit={{ opacity: 0, transform: "translateY(6px) scale(0.96)" }}
            initial={{ opacity: 0, transform: "translateY(6px) scale(0.96)" }}
            layout
            onClick={onClick}
            transition={{ duration: 0.2, ease: EASE_OUT }}
            type="button"
          >
            <AnimatePresence initial={false} mode="popLayout">
              {streaming ? (
                <motion.span
                  animate={{ opacity: 1 }}
                  className="flex items-center gap-1.5 pl-1 font-medium"
                  exit={{ opacity: 0 }}
                  initial={{ opacity: 0 }}
                  key="new"
                  transition={{ duration: 0.15 }}
                >
                  <motion.span
                    animate={{ opacity: [1, 0.3, 1] }}
                    className="size-1.5 rounded-full bg-indigo-500 dark:bg-indigo-400"
                    transition={{
                      duration: 1,
                      repeat: Number.POSITIVE_INFINITY,
                    }}
                  />
                  新回复
                </motion.span>
              ) : null}
            </AnimatePresence>
            <motion.span layout="position">
              <ArrowDown className="size-4" />
            </motion.span>
          </motion.button>
        ) : null}
      </AnimatePresence>
    </div>
  );
}

function Composer({
  controls, attached, queueEnabled,
  draft, draftRef,
  prefixAction,
  placeholder,
  responding,
  onSend,
  onStop,
}: {
  controls?:ReactNode; attached?:boolean; queueEnabled: boolean;
  draft?: AIChatProps["draft"];
  draftRef?: AIChatProps["draftRef"];
  prefixAction?: AIChatProps["prefixAction"];
  placeholder: string;
  responding: boolean;
  onSend: (text: string) => void;
  onStop: () => void;
}) {
  const [value, setValue] = useState(() => draftRef?.current ?? "");
  useLayoutEffect(() => {
    if (draftRef) draftRef.current = value;
  }, [draftRef, value]);
  const ref = useRef<HTMLTextAreaElement>(null);
  const token = prefixAction?.token ?? "";
  const trimmed = value.trimStart();
  const withPrefix = !!token && trimmed.slice(0, token.length).toLowerCase() === token &&
    (trimmed.length === token.length || /\s/.test(trimmed[token.length]));
  const content = withPrefix ? trimmed.slice(token.length).trimStart() : trimmed;
  const canSend = (!!content || !!attached) && (!responding || queueEnabled);

  const lastDraft = useRef<AIChatProps["draft"]>(undefined);
  useLayoutEffect(() => {
    if (!draft || lastDraft.current === draft) return;
    lastDraft.current = draft;
    setValue((text) => draft.prompt && text.trim() ? text + "\n" + draft.prompt : draft.prompt);
    ref.current?.focus();
  }, [draft]);

  // Grow with the text, up to five lines, then scroll.
  // biome-ignore lint/correctness/useExhaustiveDependencies: re-measure when the text changes
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) {
      return;
    }
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 120)}px`;
  }, [value]);

  const submit = () => {
    if (!canSend) {
      return;
    }
    onSend(value.trim());
    setValue("");
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      event.nativeEvent.keyCode !== 229 && !event.nativeEvent.isComposing
    ) {
      event.preventDefault();
      submit();
    }
  };

  return (
    <div data-composer="" className="shrink-0 px-3 pt-2 pb-3">
      <div className="rounded-[22px] bg-zinc-950/[0.035] p-1 ring-1 ring-black/[0.03] transition-[background-color,box-shadow] duration-200 has-[textarea:focus-visible]:bg-indigo-500/[0.07] has-[textarea:focus-visible]:ring-indigo-500/20 dark:bg-white/[0.035] dark:ring-white/[0.04] dark:has-[textarea:focus-visible]:bg-indigo-400/[0.08] dark:has-[textarea:focus-visible]:ring-indigo-400/25">
        <div
          className={cn(
            "flex items-end gap-2 rounded-[18px] bg-white py-1.5 pr-1.5 pl-4 ring-1 ring-black/[0.06] dark:bg-zinc-900 dark:ring-white/[0.08]",
            "shadow-[0_1px_2px_rgb(0_0_0/0.04),0_12px_32px_-16px_rgb(0_0_0/0.18)] dark:shadow-[inset_0_1px_0_rgb(255_255_255/0.06),0_12px_32px_-16px_rgb(0_0_0/0.7)]",
            "transition-shadow duration-150 has-[textarea:focus-visible]:ring-indigo-500/30 dark:has-[textarea:focus-visible]:ring-indigo-400/30"
          )}
        >
          {controls}
          {prefixAction && (
            <Button
              type="button"
              className="flex h-8 shrink-0 items-center gap-1 rounded-lg bg-transparent px-2 text-xs text-slate-500 hover:bg-slate-100 aria-pressed:bg-indigo-50 aria-pressed:text-indigo-700"
              aria-pressed={withPrefix}
              aria-label={prefixAction.label}
              title={prefixAction.label}
              onClick={() => {
                setValue(withPrefix ? content : prefixAction.token + " " + trimmed);
                ref.current?.focus();
              }}
            >
              {prefixAction.icon}{prefixAction.token}
            </Button>
          )}
          <Textarea
            aria-label="对话输入"
            className="min-h-8 flex-1 resize-none bg-transparent py-[5px] text-[14px] text-zinc-900 leading-[22px] caret-indigo-500 outline-hidden placeholder:text-zinc-400 dark:text-zinc-100 dark:placeholder:text-zinc-500 [@media(pointer:coarse)]:text-base"
            onChange={(e) => setValue(e.target.value)}
            onKeyDown={onKeyDown}
            placeholder={placeholder}
            ref={ref}
            rows={1}
            value={value}
          />
          <span
            aria-hidden="true"
            className={cn(
              "mb-[7px] hidden h-[18px] items-center rounded-[5px] bg-zinc-50 px-1.5 font-sans text-[10.5px] text-zinc-500 shadow-[0_0_0_1px_rgb(0_0_0/0.07),0_1px_0_rgb(0_0_0/0.06)] transition-opacity duration-150 sm:flex dark:bg-white/[0.05] dark:text-zinc-400 dark:shadow-[0_0_0_1px_rgb(255_255_255/0.08)] [@media(pointer:coarse)]:hidden",
              canSend ? "opacity-100" : "opacity-0"
            )}
          >
            {responding ? "↵ 排队" : "↵ 发送"}
          </span>
          {queueEnabled && responding && canSend && (
            <ComposerAction mode="queue" draft={value.trim() || (attached ? "附件" : "")} onSend={submit} onStop={onStop} />
          )}
          <Button
            aria-label={responding ? "停止回复" : "发送消息"}
            className={cn(
              "relative size-8 shrink-0 rounded-full",
              "focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-indigo-500/60",
              "transition-[background-color,color] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)]",
              responding || canSend
                ? "bg-zinc-900 text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.14),0_1px_2px_rgb(0_0_0/0.16)] hover:bg-zinc-800 active:bg-zinc-700 dark:bg-white dark:text-zinc-900 dark:hover:bg-zinc-200"
                : "bg-black/5 text-black/30 dark:bg-white/10 dark:text-white/30"
            )}
            disabled={!(responding || canSend)}
            onClick={responding ? onStop : submit}
            type="button"
          >
            <Swap
              active={responding}
              off={<ArrowUp className="size-4" strokeWidth={2.25} />}
              on={<span className="size-2.5 rounded-[2px] bg-current" />}
            />
          </Button>
        </div>
      </div>
    </div>
  );
}
