// Kokonut UI • AI Code Run. The native receipt drives every transition.
// The host exposes a batch of immutable inputs, never a per-file program counter.
import {CodeXml, GitBranch, GitCommitHorizontal, FolderGit2} from 'lucide-react'
import {AnimatePresence, MotionConfig, motion, useReducedMotion} from 'motion/react'
import {useEffect, useRef, useState, type ReactNode} from 'react'
import type {SavedSetup} from '../../api/setup'
import {useRowWindow} from '../../pages/useRowWindow'
import {cn} from '@/lib/utils'

const EASE_OUT = [0.23, 1, 0.32, 1] as const
const EASE_DRAWER = [0.32, 0.72, 0, 1] as const
const LINE_HEIGHT = 28
const tone={running:'var(--gold)',done:'var(--positive)',error:'var(--danger)'}
type Status = keyof typeof tone
type Source={name:string;branch?:string;commit:string}

function StatusLabel({status,still}:{status:Status;still:boolean}){
  return <span className="flex items-center gap-1.5" style={{color:tone[status]}}>
    <motion.span aria-hidden="true" className="size-1.5 rounded-full bg-current"
      animate={status==='running'&&!still?{opacity:[1,.3,1]}:{opacity:1}}
      transition={status==='running'&&!still?{duration:1,repeat:Infinity}:{duration:0}}/>
    {{running:'进行中',done:'完成',error:'失败'}[status]}
  </span>
}

type RunProps={
  sources:readonly Source[]
  status:Status
  title:string
  children?:ReactNode
}

function Run({sources,status,title,children}:RunProps){
  const windowed=useRowWindow(sources,LINE_HEIGHT)
  const reduced=useReducedMotion()
  const still=!!reduced||document.documentElement.hasAttribute('data-reduce-motion')
  return <MotionConfig reducedMotion={still?'always':'user'}>
    <div data-state={status} className="my-3 flex w-full min-w-0 flex-col">
      <AutoHeight className="rounded-[18px] border border-solid border-white/10 bg-slate-300/[0.055] shadow-[inset_0_1px_0_#fff1] backdrop-blur-xl">
        <div className="flex h-9 items-center gap-2 px-3 text-xs">
          <CodeXml aria-hidden="true" className="text-primary"/>
          <strong>{title}</strong>
          <span className="ml-auto flex shrink-0 items-center gap-1.5">
            <AnimatePresence initial={false} mode="popLayout">
              <motion.span animate={{opacity:1,y:0}} exit={{opacity:0,y:-4}}
                initial={{opacity:0,y:4}} key={status} transition={{duration:still?0:.2,ease:EASE_OUT}}>
                <StatusLabel status={status} still={still}/>
              </motion.span>
            </AnimatePresence>
          </span>
        </div>
        <div className="overflow-hidden rounded-[14px] bg-slate-950/50 ring-1 ring-white/[0.06]">
          <div {...windowed.frame} className="relative max-h-44 overflow-auto py-2 font-mono text-xs" style={{...windowed.frame.style,maxHeight:'11rem'}}>
            <motion.span aria-hidden="true" className="absolute inset-x-0 top-2"
              style={{borderLeft:'2px solid currentColor',color:tone[status],
                background:'linear-gradient(90deg,color-mix(in srgb,currentColor 10%,transparent),transparent)'}}
              initial={false} animate={{height:LINE_HEIGHT*sources.length}}
              transition={{duration:still?0:.18,ease:EASE_OUT}}/>
            <div className="relative min-w-max" style={windowed.spacer}>
              {windowed.rows.map(({name,branch,commit},offset)=>
                <div key={windowed.start+offset} data-read-row={windowed.start+offset} className="flex items-center gap-2 pr-4" style={{height:LINE_HEIGHT}}>
                  <span aria-hidden="true" className="w-8 select-none pr-1 text-right tabular-nums" style={{color:tone[status]}}>{windowed.start+offset+1}</span>
                  <FolderGit2 aria-hidden="true" className="size-3.5 text-muted-foreground"/>
                  <bdi>{name}</bdi>
                  {branch&&<><GitBranch aria-hidden="true" className="ml-1 size-3.5 text-muted-foreground"/>
                    <bdi className="text-emerald-200">{branch}</bdi></>}
                  <GitCommitHorizontal aria-hidden="true" className="ml-auto size-3.5 text-muted-foreground"/>
                  <bdi title={commit} className="text-amber-200">{/^[0-9a-f]{40,64}$/i.test(commit)?commit.slice(0,10):commit}</bdi>
                </div>)}
            </div>
          </div>
          {children&&<motion.div className="border-t border-solid border-white/10 px-2"
            key={status} initial={{opacity:0,y:4}} animate={{opacity:1,y:0}}
            transition={{duration:still?0:.24,ease:EASE_OUT}}>{children}</motion.div>}
        </div>
      </AutoHeight>
    </div>
  </MotionConfig>
}

export default function AICodeRun({repositories,status,children}:SavedSetup&{status:Status;children?:ReactNode}){
  return <Run sources={repositories} status={status} title="代码索引">{children}</Run>
}

export function AnalysisRun({repository,revision}:{repository:string;revision:string}){
  return <Run sources={[{name:repository,commit:revision}]} status="running" title="代码分析"/>
}

/** Eases the card to its content's height when the content grows. */
function AutoHeight({
  className,
  children,
}: {
  className?: string;
  children: ReactNode;
}) {
  const innerRef = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number | "auto">("auto");

  useEffect(() => {
    const inner = innerRef.current;
    if (!inner || typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(() => {
      if (inner.offsetHeight) setHeight(inner.offsetHeight);
    });
    observer.observe(inner);
    return () => observer.disconnect();
  }, []);

  return (
    <motion.div
      animate={{ height }}
      className={cn("overflow-hidden", className)}
      initial={false}
      transition={{ duration: 0.3, ease: EASE_DRAWER }}
    >
      <div className="p-1" ref={innerRef}>
        {children}
      </div>
    </motion.div>
  );
}
