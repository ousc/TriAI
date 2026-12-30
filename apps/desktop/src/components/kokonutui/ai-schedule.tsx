"use client";

/**
 * @author: @kokonutui
 * @description: AI Schedule
 * @version: 1.1.0
 * @date: 2026-11-05
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import { Clock3, Pause, Play, Power } from "lucide-react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { useId, useState } from "react";
import { Button } from "@/components/ui/Button";
import { Input } from "@/components/ui/Fields";
import WheelPicker, { type WheelColumn } from "@/components/kokonutui/wheel-picker";
import { Notice } from "@/ui/Controls";
import { cn } from "@/lib/utils";

const EASE_OUT = [0.23, 1, 0.32, 1] as const;
const PRESETS = [60, 300, 900, 3600, 86400] as const;

// An elapsed interval, independent of time zones and daylight saving time.
const UNITS = [
  { id: "days", label: "天", count: 366, scale: 86400 },
  { id: "hours", label: "时", count: 24, scale: 3600 },
  { id: "minutes", label: "分", count: 60, scale: 60 },
  { id: "seconds", label: "秒", count: 60, scale: 1 },
] as const;
const COLUMNS: WheelColumn[] = UNITS.map(({ id, label, count }) => ({
  id, label, loop: id !== "days", className: "min-w-0 flex-1",
  options: Array.from({ length: count }, (_, n) => ({
    value: String(n), label: id === "days" ? String(n) : String(n).padStart(2, "0"),
  })),
}));

function splitInterval(seconds: number) {
  return Object.fromEntries(UNITS.map(({ id, count, scale }) =>
    [id, String(Math.floor(seconds / scale) % count)]));
}

function joinInterval(value: Record<string, string>) {
  return UNITS.reduce((sum, { id, scale }) => sum + Number(value[id]) * scale, 0);
}

interface AIScheduleProps {
  enabled: boolean;
  paused: boolean;
  seconds: number;
  lastSuccess: string | null;
  nextSync: string | null;
  onConfigure: (policy: { enabled: boolean; paused: boolean; interval_seconds: number }) => void;
}

function duration(seconds: number) {
  for (const [unit, label] of [[86400, "天"], [3600, "小时"], [60, "分钟"]] as const) {
    if (seconds % unit === 0) return seconds / unit + " " + label;
  }
  return seconds + " 秒";
}

function time(epoch: string | null) {
  if (epoch === null) return "—";
  const date = new Date(Number(epoch) * 1000);
  return Number.isFinite(date.getTime()) ? date.toLocaleString("zh-CN") : "时间不可用";
}

// Compare durations on a common scale. Only the scheduler supplies timestamps.
// An unsaved draft must never appear to have moved the next run.
function DayLanes({ seconds, draft, restore }: {
  seconds: number; draft?: number; restore: () => void;
}) {
  const end = Math.max(seconds, draft ?? 0);
  const pct = (n: number) => (100 * n / end) + "%";
  function lane(label: string, value: number, preview: boolean) {
    return (
      <span className="flex w-full items-center gap-3 text-xs tabular-nums">
        <span className="w-10 shrink-0 text-muted-foreground">{label}</span>
        <span className="relative h-1.5 flex-1 rounded-full bg-white/[0.07]">
          <motion.span
            aria-hidden="true"
            className={cn("absolute inset-y-0 left-0 min-w-1 rounded-full",
              preview ? "bg-amber-300/60" : "bg-sky-200/45")}
            initial={false}
            animate={{width:pct(value)}}
            transition={{ duration: 0.3, ease: EASE_OUT }}
          >
            <motion.span
              className={cn("absolute -inset-y-1 right-0 w-1 rounded-full",
                preview ? "bg-amber-200" : "bg-sky-100")}
              initial={{ opacity: 0, scaleY: 0.4 }}
              animate={{ opacity: 1, scaleY: 1 }}
              transition={{ duration: 0.3, ease: EASE_OUT, delay: 0.1 }}
            />
          </motion.span>
        </span>
        <span className="min-w-20 text-right">{duration(value)}</span>
      </span>
    );
  }
  return (
    <div className="grid gap-2 px-1 py-2">
      <Button type="button" aria-label={"恢复当前周期 " + duration(seconds)}
        className="w-full" style={{padding: "4px 0"}} disabled={draft === seconds} onClick={restore}>
        {lane("当前", seconds, false)}
      </Button>
      <AnimatePresence initial={false}>
        {draft !== undefined && draft !== seconds && (
          <motion.div
            className="overflow-hidden py-0.5 text-amber-200"
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            transition={{ duration: 0.25, ease: EASE_OUT }}
          >
            {lane("预览", draft, true)}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function SlotRow({ seconds, checked, choose }: {
  seconds: number; checked: boolean; choose: () => void;
}) {
  return (
    <Button
      type="button"
      aria-pressed={checked}
      className={cn("rounded-xl px-3 py-2 text-sm tabular-nums",
        checked ? "ring-1 ring-amber-100/25" : "text-muted-foreground")}
      onClick={choose}
    >
      <span aria-hidden="true" className={cn(
        "flex size-3.5 shrink-0 items-center justify-center rounded-full ring-1",
        checked ? "bg-amber-300/20 ring-amber-200" : "ring-white/25"
      )}>
        <motion.span
          className="size-1.5 rounded-full bg-amber-200"
          initial={false}
          animate={{ scale: checked ? 1 : 0.5, opacity: checked ? 1 : 0 }}
          transition={{ duration: 0.15, ease: EASE_OUT }}
        />
      </span>
      {duration(seconds)}
    </Button>
  );
}

export default function AISchedule({
  enabled, paused, seconds, lastSuccess, nextSync, onConfigure,
}: AIScheduleProps) {
  const [interval, edit] = useState(String(seconds));
  // A manual override cancels any unfinished fling in the previous drum.
  const [wheelKey, resetWheel] = useState(0);
  function manual(value: string) {
    resetWheel(n => n + 1);
    edit(value);
  }
  const hint = useId();
  const valid = /^[1-9][0-9]{0,7}$/.test(interval) && Number(interval) <= 31536000;
  const draft = valid ? Number(interval) : undefined;
  // Keep an invalid wheel selection (zero or over 365 days) visible so the
  // next correction starts from that selection, not the last published value.
  const wheelSeconds = /^\d{1,8}$/.test(interval) && Number(interval) < 366 * 86400
    ? Number(interval) : seconds;
  const changed = interval !== String(seconds);
  const state = !enabled ? "已关闭" : paused ? "已暂停" : "已启用";
  const status = "定时同步 · " + state + " · " + seconds + " 秒";
  const reduced = document.documentElement.hasAttribute("data-reduce-motion");
  return (
    <MotionConfig reducedMotion={reduced ? "always" : "user"}>
      <div
        role="group"
        aria-label={status}
        className="my-4 min-w-0 rounded-[22px] bg-gradient-to-br from-sky-100/[0.09] to-slate-950/35 p-4 shadow-[inset_0_1px_1px_#ffffff1a] ring-1 ring-white/10 backdrop-blur-xl"
      >
        <div className="flex flex-wrap items-center gap-2">
          <Clock3 aria-hidden="true" className="text-primary"/>
          <strong className="mr-auto">{status}</strong>
          {enabled && (
            <Button type="button" data-policy="pause"
              onClick={() => onConfigure({enabled, paused: !paused, interval_seconds: seconds})}>
              {paused ? <Play aria-hidden="true"/> : <Pause aria-hidden="true"/>}
              {paused ? "恢复定时同步" : "暂停定时同步"}
            </Button>
          )}
          <Button type="button" data-policy="toggle"
            onClick={() => onConfigure({enabled: !enabled, paused: false, interval_seconds: seconds})}>
            <Power aria-hidden="true"/>{enabled ? "关闭定时同步" : "启用定时同步"}
          </Button>
        </div>
        <div className="mt-2 flex flex-wrap justify-between gap-2 text-xs text-muted-foreground tabular-nums">
          <span>最近成功 · {time(lastSuccess)}</span>
          <span>下次同步 · {enabled && !paused ? time(nextSync) : "—"}</span>
        </div>
        <form data-sync-draft={changed || undefined} onSubmit={event => {
          event.preventDefault();
          if (draft !== undefined && changed) onConfigure({enabled, paused, interval_seconds: draft});
        }}>
          <div className="mt-4 grid grid-cols-[repeat(auto-fit,minmax(min(100%,17rem),1fr))] items-center gap-5">
            <div className="min-w-0">
              <div aria-hidden="true" className="mb-1 grid grid-cols-4 px-3 text-center text-xs text-muted-foreground">
                {COLUMNS.map(column => <span key={column.id}>{column.label}</span>)}
              </div>
              <WheelPicker
                key={wheelKey}
                label="同步间隔"
                columns={COLUMNS}
                value={splitInterval(wheelSeconds)}
                onValueChange={selection => edit(String(joinInterval(selection)))}
              />
            </div>
            <div className="grid min-w-0 gap-3">
              <div className="flex flex-wrap gap-1.5" role="group" aria-label="常用周期">
                {PRESETS.map(value => (
                  <SlotRow key={value} seconds={value} checked={draft === value}
                    choose={() => manual(String(value))}/>
                ))}
              </div>
              <DayLanes seconds={seconds} draft={draft} restore={() => manual(String(seconds))}/>
              <div className="flex flex-wrap items-end gap-3">
                <label className="min-w-0 flex-1 text-xs text-muted-foreground" style={{ margin: 0 }}>
                  周期（秒）
                  <Input data-policy="period" aria-label="周期（秒）" inputMode="numeric"
                    className="field w-full tabular-nums" value={interval} aria-invalid={!valid}
                    aria-describedby={valid ? undefined : hint} onChange={e => manual(e.target.value)}/>
                </label>
                <Button type="submit" data-policy="apply" className="primary" disabled={!valid || !changed}>
                  应用周期
                </Button>
              </div>
              {!valid && <Notice id={hint} tone="error">1–31536000 秒，限整数</Notice>}
            </div>
          </div>
        </form>
      </div>
    </MotionConfig>
  );
}
