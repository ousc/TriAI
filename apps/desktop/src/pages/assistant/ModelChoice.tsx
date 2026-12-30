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

import React from "react";
import { CodexMark, ClaudeMark } from "@/ui/clients/marks";
import "./ModelChoice.css";
import { Menu } from "@base-ui/react/menu";
import { Check, Cpu, ChevronDown, Settings2 } from "lucide-react";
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
import { Button } from "@/preview/ui/button";
import { cn } from "@/lib/utils";

export interface ModelOption {
  id: string;
  name: string;
  description?: string;
  group: string;
  provider: string;
  levels: string[];
  icon: ReactNode;
}

interface AIModelSelectorProps extends Omit<ComponentProps<"div">, "children" | "onChange"> {
  fallback:ModelOption;
  manage:()=>void;
  models: ModelOption[];
  value: string;
  onValueChange: (id: string) => void;
  disabled?: boolean;
}

const EASE_OUT = [0.23, 1, 0.32, 1] as const;

function AIModelSelector({
  fallback, manage, models, value, onValueChange, disabled, className, ref, ...props
}: AIModelSelectorProps) {
  const model = models.find((item) => item.id === value) ?? fallback;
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
          if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
        }}
        ref={rootRef}
      >
        <div className="relative flex items-center">
          <Button variant="ghost" size="sm"
            aria-controls={panelId}
            aria-expanded={open}
            disabled={disabled}
            aria-label={`选择模型 · ${model.group} · ${model.name}`}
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
            <span className="font-medium truncate" title={model.group+" · "+model.name}>{model.name}</span>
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
                className="absolute bottom-full left-0 z-40 mb-2 w-60 max-w-[calc(100vw-2rem)] origin-bottom-left rounded-xl bg-white p-1 shadow-[0_8px_24px_-8px_rgb(0_0_0/0.18)] ring-1 ring-black/10 dark:bg-zinc-900 dark:ring-white/10"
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
                <div className="mc-options" aria-label="选择模型" role="radiogroup">
                  {models.map((option, index) => {
                    const selected = option.id === model.id;
                    return (
                      <React.Fragment key={option.id}>
                      {models[index-1]?.provider!==option.provider && <div className="mc-caption">{option.group}</div>}
                      <Button variant="ghost" size="sm"
                        aria-checked={selected}
                        className="flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left outline-hidden transition-colors duration-150 hover:bg-zinc-100 focus-visible:bg-zinc-100 dark:focus-visible:bg-white/5 dark:hover:bg-white/5"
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
                        tabIndex={selected || (!model.id && index===0) ? 0 : -1}
                        type="button"
                      >
                        <span className="flex size-4 shrink-0 items-center justify-center [&>*]:size-3.5">
                          {option.icon}
                        </span>
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-sm text-zinc-900 dark:text-zinc-100">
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
                      </Button></React.Fragment>
                    );
                  })}
                </div>

                <Button variant="ghost" size="sm" className="mc-manage" type="button" onClick={()=>{setOpen(false);manage()}}><Settings2 aria-hidden/>模型提供商</Button>
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </div>
    </MotionConfig>
  );
}


// Kokonut UI AI Prompt · Effort control (MIT)
/** Rising bars, filled up to the current effort, like a signal meter. */
function EffortBars({ count, level }: { count: number; level: number }) {
  return (
    <span aria-hidden="true" className="flex h-3 items-end gap-[2px]">
      {Array.from({ length: count }, (_, i) => (
        <span
          className={cn(
            "w-[3px] rounded-[1px] transition-colors duration-200",
            i <= level
              ? "bg-orange-500 dark:bg-orange-400"
              : "bg-black/15 dark:bg-white/20"
          )}
          // biome-ignore lint/suspicious/noArrayIndexKey: fixed bars, never reordered
          key={i}
          style={{
            height: `${((i + 1) / count) * 100}%`,
            // Bars fill bottom up and empty top down.
            transitionDelay: `${(i <= level ? i : count - 1 - i) * 30}ms`,
          }}
        />
      ))}
    </span>
  );
}

const ghostButton = cn(
  "flex h-8 items-center gap-1.5 rounded-full px-2.5 text-black/70 text-xs dark:text-white/70",
  "hover:bg-black/5 hover:text-black data-popup-open:bg-black/5 data-popup-open:text-black",
  "dark:data-popup-open:bg-white/10 dark:data-popup-open:text-white dark:hover:bg-white/10 dark:hover:text-white",
  "transition-[background-color,color] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)]",
  "focus-visible:outline-hidden focus-visible:ring-2 focus-visible:ring-blue-500/60"
);

// The menus are Base UI's, styled here, so they look and behave the same
// whichever primitives the host's shadcn setup uses.
const menuPanel = cn(
  "min-w-[8rem] origin-(--transform-origin) overflow-hidden rounded-xl border border-black/10 bg-white p-1 text-zinc-950 shadow-[0_8px_24px_-8px_rgb(0_0_0/0.18)] outline-none",
  "dark:border-white/10 dark:bg-zinc-900 dark:text-zinc-50",
  // Grows out of its trigger.
  "transition-[opacity,scale] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] data-ending-style:scale-95 data-starting-style:scale-95 data-ending-style:opacity-0 data-starting-style:opacity-0 motion-reduce:transition-none"
);

const menuItem =
  "relative flex cursor-default select-none items-center rounded-sm text-sm outline-none transition-colors data-disabled:pointer-events-none data-highlighted:bg-zinc-100 data-highlighted:text-zinc-900 data-disabled:opacity-50 dark:data-highlighted:bg-zinc-800 dark:data-highlighted:text-zinc-50";

const menuLabel =
  "px-2 pt-1.5 pb-1 text-[11px] text-black/60 dark:text-white/60";

function EffortMenu({
  efforts,
  value,
  onChange,
}: {
  efforts: string[];
  value: string;
  onChange: (effort: string) => void;
}) {
  const level = Math.max(0, efforts.indexOf(value));
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={`推理强度 · ${levelName(value)}`}
        className={ghostButton}
      >
        <EffortBars count={efforts.length} level={level} />
        <span className="tabular-nums">{levelName(value)}</span>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner
          align="start"
          className="z-50"
          side="top"
          sideOffset={8}
        >
          <Menu.Popup className={cn(menuPanel, "w-40 max-h-[60vh] overflow-auto")}>
            {/* Highest first, so the list reads like the bars: up is more. */}
            <Menu.RadioGroup
              onValueChange={(effort: string) => onChange(effort)}
              value={value}
            >
              <Menu.GroupLabel className={menuLabel}>推理强度</Menu.GroupLabel>
              {[...efforts].reverse().map((effort) => {
                const index = efforts.indexOf(effort);
                return (
                  <Menu.RadioItem
                    className={cn(menuItem, "gap-2.5 rounded-lg px-2 py-1.5")}
                    closeOnClick
                    key={effort}
                    value={effort}
                  >
                    <EffortBars count={efforts.length} level={index} />
                    <span className="min-w-0 flex-1">
                      <span className="block text-black text-xs dark:text-white">
                        {levelName(effort)}
                      </span>
                    </span>
                    <Check
                      aria-hidden="true"
                      className={cn(
                        "size-3.5 shrink-0 text-black dark:text-white",
                        effort !== value && "invisible"
                      )}
                    />
                  </Menu.RadioItem>
                );
              })}
            </Menu.RadioGroup>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

const names=new Map(Object.entries({none:"关闭",minimal:"最小",low:"低",medium:"中",high:"高",xhigh:"超高",max:"最高",auto:"自动",default:"默认",persistent:"持续",ultra:"极高"}))
export function levelName(id:string){return names.get(id.toLowerCase())??id}
type Provider={id:string;name:string;models:string[];enabled:boolean;reasoning?:Record<string,string[]>;defaults?:Record<string,string>}
type Props={
  providers:Provider[];model:string;provider:string;effort:string;disabled:boolean;loading:boolean;
  choose:(value:{provider:string;model:string;effort:string})=>void;manage:()=>void;
}
export function ModelChoice({providers,model,provider,effort,choose,disabled,loading,manage}:Props){
  const catalog=new Map(providers.map(p=>[p.id,p]))
  const choices:ModelOption[]=[]
  for(const p of catalog.values()){
    if(!p.enabled)continue
    const Icon=p.id==='codex'?CodexMark:p.id==='claude'?ClaudeMark:Cpu
    for(const name of new Set(p.models)){
      if(!name.trim())continue
      const known=p.reasoning?.[name]
      const levels=Array.isArray(known)?[...new Set(known.filter(x=>typeof x==='string'&&x.trim()))]:[]
      choices.push({id:JSON.stringify([p.id,name]),group:p.name,provider:p.id,name,levels,icon:<Icon size={15}/>})
    }
  }
  const selected=choices.find(m=>m.name===model&&m.provider===provider)
  const strength=(m:ModelOption)=>m.levels.includes(effort)?effort:m.levels.includes('medium')?'medium':m.levels[0]??''
  const change=(id:string)=>{
    const next=choices.find(m=>m.id===id)
    if(!next)return
    const preferred=catalog.get(next.provider)?.defaults?.[next.name]
    choose({provider:next.provider,model:next.name,effort:preferred&&next.levels.includes(preferred)?preferred:strength(next)})
  }
  const preferred=catalog.get(provider)?.defaults?.[model]
  const normal=selected?(selected.levels.includes(effort)?effort:preferred&&selected.levels.includes(preferred)?preferred:strength(selected)):''
  useEffect(()=>{
    if(!disabled&&selected?.levels.length&&effort!==normal)choose({model,provider,effort:normal})
  },[effort,normal,disabled,model,provider,selected?.levels.length,choose])
  // Removing a configured endpoint must not silently route a prompt to another host.
  const unavailable:ModelOption={id:'',name:'选择模型',provider:'',group:'',levels:[],icon:<Cpu size={15}/>}
  return <div className="mc-toolbar">
    {choices.length?<AIModelSelector disabled={disabled} models={choices} value={selected?.id??''} manage={()=>manage?.()} onValueChange={change} className="triai-model-choice" fallback={unavailable}/>
      :<Button type="button" variant="ghost" size="sm" onClick={manage}><Settings2/>{loading?'读取模型…':'模型提供商'}</Button>}
    {!!selected?.levels.length&&<EffortMenu key={selected.id} efforts={selected.levels} value={normal} onChange={level=>!disabled&&choose({model,provider,effort:level})}/>}
  </div>
}
