import {TriMark} from '../../ui/brand/TriMark'
/**
 * @author: @dorianbaffier
 * @description: Split Nav
 * @version: 2.0.0
 * @date: 2026-10-14
 * @license: MIT
 * @website: https://kokonutui.com
 * @github: https://github.com/kokonut-labs/kokonutui
 */

import {
  animate,
  type MotionValue,
  motion,
  motionValue,
  useReducedMotion,
  useTransform,
} from "motion/react";
import {
  type KeyboardEvent, type MouseEvent, type PointerEvent, type Ref,
  useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore,
} from "react";
import type { LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { composing } from "@/navigation/keyboard";
import "./morphic-navbar.css";

interface NavItem {
  id: string;
  name: string;
  icon: LucideIcon;
  select: () => void;
}

interface MorphicNavbarProps {
  items: NavItem[];
  current: string;
}

/** Gap opened on each side of the active link, in px. */
const SPLIT = 8;
/** Gap a hovered link opens around itself, in px. */
const HOVER_SPLIT = 2;
/** Movement before a press turns into a scrub, in px. */
const DRAG_SLOP = 4;
/** Seconds of release velocity added to where a flick lands. */
const PROJECTION = 0.16;
/** Pointer samples older than this (ms) do not count toward release velocity. */
const VELOCITY_WINDOW = 90;
const SPRING = { type: "spring", bounce: 0.15, visualDuration: 0.32 } as const;

const round2 = (v: number) => Math.round(v * 100) / 100;
const clamp = (v: number, min: number, max: number) =>
  Math.min(max, Math.max(min, v));

/** How much link `k` is "the split one" when the split sits at `focus`. */
const bump = (focus: number, k: number) => Math.max(0, 1 - Math.abs(focus - k));

/**
 * x offset of every link for a split centred on `focus`, which may be
 * fractional while scrubbing. Offsets are centred so the bar grows evenly on
 * both sides.
 */
const splitOffsets = (count: number, focus: number, hover: number | null) => {
  const cumulative = [0];
  let total = 0;
  for (let joint = 0; joint < count - 1; joint++) {
    let gap = SPLIT * Math.max(bump(focus, joint), bump(focus, joint + 1));
    const hoverJoint =
      hover !== null &&
      hover !== Math.round(focus) &&
      (joint === hover - 1 || joint === hover);
    if (hoverJoint) {
      gap = Math.max(gap, HOVER_SPLIT);
    }
    total += gap;
    cumulative.push(total);
  }
  return cumulative.map((x) => round2(x - total / 2));
};

/** Fractional link index under a row-local x, from the links' centres. */
const indexAt = (centers: number[], x: number) => {
  const last = centers.length - 1;
  if (last <= 0 || x <= (centers[0] ?? 0)) {
    return 0;
  }
  for (let k = 0; k < last; k++) {
    const a = centers[k] ?? 0;
    const b = centers[k + 1] ?? a;
    if (x < b) {
      return k + (x - a) / Math.max(1, b - a);
    }
  }
  return last;
};

interface DragState {
  pointerId: number;
  startX: number;
  rowLeft: number;
  scrubbing: boolean;
  focus: number;
  samples: { x: number; t: number }[];
}

const releaseVelocity = (samples: DragState["samples"], now: number) => {
  const recent = samples.filter((s) => now - s.t <= VELOCITY_WINDOW);
  const first = recent[0];
  const last = recent.at(-1);
  if (!(first && last) || last.t === first.t) {
    return 0;
  }
  return ((last.x - first.x) / (last.t - first.t)) * 1000;
};

function observePreference(notify: () => void) {
  const observer = new MutationObserver(notify);
  observer.observe(document.documentElement, {attributes:true, attributeFilter:["data-reduce-motion"]});
  return () => observer.disconnect();
}

interface SegmentProps {
  item: NavItem;
  x: MotionValue<number>;
  prevX?: MotionValue<number>;
  nextX?: MotionValue<number>;
  highlighted: boolean;
  current: boolean;
  linkRef: Ref<HTMLButtonElement>;
  onHover: (event: PointerEvent<HTMLDivElement>, entering: boolean) => void;
}

function Segment({item, x, prevX, nextX, highlighted, current, linkRef, onHover}:SegmentProps) {
  const Icon = item.icon;
  // Round each end independently as the split opens, keeping adjacent
  // translucent segments joined without stacking multiple glass fills.
  const transform = useTransform(() => `translate3d(${x.get()}px,0,0)`);
  const radius = useTransform(() => {
    const left = prevX ? clamp(3 + (x.get()-prevX.get())*2.5, 3, 23) : 23;
    const right = nextX ? clamp(3 + (nextX.get()-x.get())*2.5, 3, 23) : 23;
    return `${left}px ${right}px ${right}px ${left}px`;
  });
  return <motion.div className="morph-piece" style={{transform, borderRadius:radius}}
    onPointerEnter={event=>onHover(event,true)} onPointerLeave={event=>onHover(event,false)}>
    <Button type="button" ref={linkRef} data-workspace-page={item.id}
      aria-current={current?"page":undefined} data-lit={highlighted||undefined}
      onClick={item.select}>
      <Icon aria-hidden="true" /><span>{item.name}</span>
    </Button>
  </motion.div>;
}

function CompactNavbar({items,current}:MorphicNavbarProps) {
  const count=items.length;
  const activeIndex=items.findIndex(item=>item.id===current);
  const [previewIndex,setPreviewIndex]=useState<number|null>(null);
  const [hoverIndex,setHoverIndex]=useState<number|null>(null);
  const rowRef=useRef<HTMLDivElement>(null);
  const linkRefs=useRef<(HTMLButtonElement|null)[]>([]);
  const centers=useRef<number[]>([]);
  const dragRef=useRef<DragState|null>(null);
  const suppressClickRef=useRef(false);
  const systemReduced=useReducedMotion();
  const appReduced=useSyncExternalStore(observePreference,
    ()=>document.documentElement.hasAttribute("data-reduce-motion"),()=>true);
  const reduced=appReduced||!!systemReduced;
  const highlightIndex=previewIndex??activeIndex;
  // The initial index only seeds the offsets. Retain the same motion values
  // when browser history changes so the segments slide into their new places.
  const xs=useMemo(()=>splitOffsets(count,activeIndex,null).map(v=>motionValue(v)),[count]);

  useLayoutEffect(()=>{
    const row=rowRef.current;
    if(!row)return;
    const measure=()=>{
      centers.current=linkRefs.current.slice(0,count).map(el=>{
        const box=el?.parentElement;
        return box?box.offsetLeft+box.offsetWidth/2:0;
      });
    };
    measure();
    if(typeof ResizeObserver==="undefined")return;
    const observer=new ResizeObserver(measure);
    observer.observe(row);
    return ()=>observer.disconnect();
  },[count]);

  function moveSplit(focus:number,hover:number|null){
    splitOffsets(count,focus,hover).forEach((target,index)=>{
      const offset=xs[index];
      if(reduced)offset.jump(target);
      else animate(offset,target,SPRING);
    });
  }
  useEffect(()=>{
    if(!dragRef.current?.scrubbing)moveSplit(highlightIndex,hoverIndex);
  },[count,highlightIndex,hoverIndex,reduced]);

  useEffect(()=>{
    if(!dragRef.current?.scrubbing)setPreviewIndex(null);
    const row=rowRef.current;
    const bar=row?.parentElement;
    if(!bar)return;
    const reveal=()=>{
      const index=linkRefs.current.indexOf(document.activeElement as HTMLButtonElement);
      const target=linkRefs.current[index<0?activeIndex:index];
      if(!target)return;
      const bounds=bar.getBoundingClientRect();
      const box=target.getBoundingClientRect();
      if(box.left<bounds.left+SPLIT||box.right>bounds.right-SPLIT)
        bar.scrollLeft+=box.left+box.width/2-bounds.left-bounds.width/2;
    };
    reveal();
    window.addEventListener('resize',reveal);
    return ()=>window.removeEventListener('resize',reveal);
  },[activeIndex]);

  const toFocus = (clientX: number, drag: DragState) =>
    clamp(
      indexAt(centers.current, clientX - drag.rowLeft),
      0,
      count - 1
    );

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || event.isPrimary === false || dragRef.current?.scrubbing) {
      return;
    }
    dragRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      rowLeft: event.currentTarget.getBoundingClientRect().left,
      scrubbing: false,
      focus: highlightIndex,
      samples: [{ x: event.clientX, t: event.timeStamp }],
    };
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) {
      return;
    }
    if (!drag.scrubbing) {
      // The button came up somewhere outside the bar.
      if (event.buttons === 0) {
        dragRef.current = null;
        return;
      }
      if (Math.abs(event.clientX - drag.startX) < DRAG_SLOP) {
        return;
      }
      drag.scrubbing = true;
      event.currentTarget.setPointerCapture(event.pointerId);
      setHoverIndex(null);
    }
    drag.samples.push({ x: event.clientX, t: event.timeStamp });
    if (drag.samples.length > 12) {
      drag.samples.shift();
    }
    drag.focus = toFocus(event.clientX, drag);
    setPreviewIndex(Math.round(drag.focus));
    moveSplit(drag.focus, null);
  };

  const endDrag = (event: PointerEvent<HTMLDivElement>, commit: boolean) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== event.pointerId) {
      return;
    }
    dragRef.current = null;
    if (!drag.scrubbing) {
      return;
    }
    setPreviewIndex(null);
    if (!commit) {
      moveSplit(activeIndex, null);
      return;
    }
    // Project the final pointer velocity before snapping to the selected page.
    const velocity = releaseVelocity(drag.samples, event.timeStamp);
    const index = Math.round(
      toFocus(event.clientX + velocity * PROJECTION, drag)
    );
    // Ignore the trusted click that may follow this pointer release.
    suppressClickRef.current = true;
    setTimeout(() => {
      suppressClickRef.current = false;
    }, 0);
    moveSplit(index, null);
    linkRefs.current[index]?.focus({preventScroll: true});
    items[index]?.select();
  };

  const onClickCapture = (event: MouseEvent<HTMLDivElement>) => {
    if (suppressClickRef.current && event.isTrusted) {
      suppressClickRef.current = false;
      event.preventDefault();
      event.stopPropagation();
    }
  };

  function onKeyDown(event:KeyboardEvent<HTMLDivElement>){
    if(event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey||
        event.shiftKey||composing(event.nativeEvent))return;
    const from=linkRefs.current.indexOf(event.target as HTMLButtonElement);
    if(from<0)return;
    let next:number;
    switch(event.key){
      case "Home": next=0;break;
      case "End": next=count-1;break;
      case "ArrowUp":case "ArrowLeft":next=(from+count-1)%count;break;
      case "ArrowDown":case "ArrowRight":next=(from+1)%count;break;
      default:return;
    }
    event.preventDefault();
    event.stopPropagation();
    linkRefs.current[next]?.focus();
  }

  const onHover = (
    index: number,
    event: PointerEvent<HTMLDivElement>,
    entering: boolean
  ) => {
    if (event.pointerType !== "mouse" || dragRef.current?.scrubbing) {
      return;
    }
    setHoverIndex((current) => {
      if (entering) {
        return index;
      }
      return current === index ? null : current;
    });
  };

  return <div role="navigation" aria-label="工作区功能" className="page-nav morphic-nav">
    <div className="morph-track" ref={rowRef}
      onClickCapture={onClickCapture} onKeyDown={onKeyDown}
      onPointerCancel={event=>endDrag(event,false)}
      onLostPointerCapture={event=>endDrag(event,false)}
      onPointerDown={onPointerDown} onPointerMove={onPointerMove}
      onPointerUp={event=>endDrag(event,true)}>
      {items.map((item,index)=><Segment key={item.id} item={item} x={xs[index]}
        linkRef={node=>{linkRefs.current[index]=node}}
        current={activeIndex===index} highlighted={highlightIndex===index}
        prevX={xs[index-1]} nextX={xs[index+1]}
        onHover={(event,entering)=>onHover(index,event,entering)}/>)}
    </div>
  </div>;
}

function observeWidth(callback:()=>void) {
  const narrow = window.matchMedia?.('(max-width: 900px)')
  narrow?.addEventListener?.('change',callback)
  return ()=>narrow?.removeEventListener?.('change',callback)
}

export function MorphicNavbar(props:MorphicNavbarProps){
  const narrow = useSyncExternalStore(observeWidth,()=>window.matchMedia?.('(max-width: 900px)').matches??false,()=>false)
  if(narrow)return <CompactNavbar {...props}/>
  return <aside className="workspace-side">
    <div className="tri-mark"><TriMark/>TriAI</div>
    <div className="tri-group">我的工作区</div>
    <div role="navigation" aria-label="工作区功能" className="side-links" onKeyDown={e=>{
      if(composing(e.nativeEvent)||e.altKey||e.metaKey||e.ctrlKey)return
      const buttons=Array.from(e.currentTarget.querySelectorAll('button'))
      const i=buttons.indexOf(e.target as HTMLButtonElement)
      const to=['ArrowDown','ArrowRight'].includes(e.key)?i+1:['ArrowUp','ArrowLeft'].includes(e.key)?i-1:e.key==='Home'?0:e.key==='End'?buttons.length-1:null
      if(i>=0&&to!==null){e.preventDefault();buttons[(to+buttons.length)%buttons.length]?.focus()}
    }}>
      {props.items.map(({name,icon:Icon,id,select})=><Button type="button" data-workspace-page={id} aria-current={props.current===id?'page':undefined} key={id} onClick={select}><Icon aria-hidden="true"/>{name}</Button>)}
    </div>
  </aside>
}
export default MorphicNavbar;
