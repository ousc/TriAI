import {memo, useId} from 'react'
import {Frame} from './Frame'

const boxes = {
  welcome: '0 0 1672 941',
  honey: '1090 381 272 272',
  mark: '1126 405 200 200',
  sync: '0 0 480 240',
}
export type BrandVariant = keyof typeof boxes

// Coordinates and timings follow assets/triai.svg. The small compositions
// share its shapes in the original coordinate system to avoid raster crops.
const drop = 'M1227 432 C1220 479 1193 507 1193 532 C1193 553 1209 566 1226 566 C1248 566 1259 549 1259 532 C1259 507 1236 487 1227 432Z'
const stars = [
  [74,79,.83],[749,151,1],[793,229,1],[1005,34,1.3],[1210,9,1.7],
  [1415,34,1.2],[1540,118,1],[1614,225,1],[1211,129,.83],[1133,365,.53],
  [1320,392,.53],[869,320,.59],[1537,323,.54],[704,86,.33],[198,648,.38],
  [445,175,.38],[461,610,.28],[65,230,.27],[1516,176,.48],[923,144,.45],
]
const threads = [
  'M793 228A435 435 0 0 1 1005 34L1120 143','M1415 34A435 435 0 0 1 1615 228',
  'M978 220A235 235 0 0 1 1444 220','M828 445Q745 417 640 349Q631 392 699 458',
  'M820 453Q669 455 561 542Q547 565 633 578','M820 456Q718 530 684 663Q718 695 792 568',
  'M1550 453Q1628 361 1684 341','M1553 463Q1646 481 1680 548',drop,
]
const branches = [
  'M36 160H444','M74 160C162 160 144 60 232 60H380',
  'M232 60C310 60 294 160 389 160',
]

function Streams({paths}: {paths: string[]}) {
  return <g fill="none" strokeLinecap="round">
    {paths.map((d,i) => <path key={d} className="tri-thread" d={d} stroke="#fff0ab"
      strokeWidth="2.4" pathLength="1000" style={{animationDelay: -(i%5)*.63+'s'}}/>)}
  </g>
}

function Constellation({id, points}: {id:string; points:number[][]}) {
  return points.map(([x,y,k],i) => <g key={x+'-'+y} transform={`translate(${x} ${y}) scale(${k})`}>
    <use href={'#'+id+'-sun'} className="tri-glint" style={{animationDelay:-(i%5)*.5+'s'}}/>
  </g>)
}

function Nectar({id,variant}: {id:string; variant: BrandVariant}) {
  const tiny = variant==='mark'
  return <>
    <g transform="translate(1226 530)">
      <circle r={tiny ? 90 : 118} className="tri-pulse" fill={`url(#${id}-${variant==='welcome'?'aura':'fire'})`}/>
      {!tiny && <g className="tri-wheel" stroke="#ffe596" strokeLinecap="round">
        {Array.from({length:48},(_,i)=><path key={i} d={`M0 44V${65+i*17%40}`}
          transform={`rotate(${i*7.5})`} opacity={i%3 ? .24 : .75} strokeWidth={i%3 ? 1 : 2}/>)}
      </g>}
    </g>
    {tiny && <path d="M1160 474 A78 78 0 1 0 1292 474" fill="none" stroke={`url(#${id}-gold)`} strokeWidth="8" strokeLinecap="round"/>}
    {/* The welcome engraving already contains the complete drop and highlights. */}
    {variant!=='welcome' && <>
      <path d={drop} fill={`url(#${id}-nectar)`} stroke="#fff7c6" strokeWidth="3"/>
      <path d="M1225 461 C1222 493 1199 508 1203 530 C1209 534 1218 499 1225 461Z" fill="#fffbdc" opacity=".92"/>
      <path d="M1251 526Q1256 544 1238 555" strokeWidth="3" fill="none" stroke="#fffdd5" strokeLinecap="round"/>
    </>}
    <Constellation id={id} points={tiny ? [[1176,450,.65],[1276,450,.65],[1248,548,.6]] :
      [[1205,523,.56],[1249,548,.48],[1227,438,.52]]}/>
    {!tiny && [[1165,597],[1224,579],[1197,553],[1251,539],[1304,517],[1258,593],[1171,524],[1279,545]]
      .map(([x,y],i)=><g key={x} transform={`translate(${x} ${y})`}>
        <circle r={1.4+i%3*.5} fill="#ffdf83" className="tri-dust" style={{animationDelay:-(i%5)*.6+'s'}}/>
      </g>)}
  </>
}

export const BrandArt = memo(function BrandArt({variant}: {variant: BrandVariant}) {
  const id = 'tri-'+useId().replace(/[^a-zA-Z0-9_-]/g,'')
  return <>
    {variant==='welcome' && <Frame/>}
    <svg className="tri-scene-art" viewBox={boxes[variant]} focusable="false" aria-hidden="true">
      <defs>
        <linearGradient id={id+'-gold'} gradientUnits={variant==='sync'?'userSpaceOnUse':'objectBoundingBox'}
          x2={variant==='sync'?480:'.15'} y2={variant==='sync'?0:1}>
          <stop stopColor="#ffe6a5"/><stop offset=".38" stopColor="#fff4ce"/>
          <stop offset=".85" stopColor="#efb85f"/><stop offset="1" stopColor="#cf8e3a"/>
        </linearGradient>
        <radialGradient id={id+'-fire'}>
          <stop stopColor="#fffbd4" stopOpacity=".9"/><stop offset=".33" stopColor="#ffb91c" stopOpacity=".55"/>
          <stop offset="1" stopColor="#ff8514" stopOpacity="0"/>
        </radialGradient>
        {variant==='welcome' && <radialGradient id={id+'-aura'}>
          <stop offset=".22" stopColor="#ffb91c" stopOpacity="0"/>
          <stop offset=".42" stopColor="#ffb91c" stopOpacity=".43"/>
          <stop offset="1" stopColor="#ff8514" stopOpacity="0"/>
        </radialGradient>}
        <linearGradient id={id+'-nectar'} x2=".18" y2="1">
          <stop stopColor="#fffcd9"/><stop offset=".37" stopColor="#ffad00"/><stop offset=".58" stopColor="#d76a04"/>
          <stop offset=".86" stopColor="#ffbc0b"/><stop offset="1" stopColor="#fff195"/>
        </linearGradient>
        <g id={id+'-sun'}>
          <circle r="26" fill={`url(#${id}-fire)`}/>
          <path d="M0 -21 Q1 -1 15 0 Q1 1 0 21 Q-1 1 -15 0 Q-1 -1 0 -21" fill="#fff1c7"/>
        </g>
      </defs>
      {variant==='sync' ? <>
        <g stroke={`url(#${id}-gold)`} fill="none" strokeWidth="4" strokeLinecap="round" opacity=".72">
          {branches.map(d=><path d={d} key={d}/>)}
        </g>
        <Streams paths={branches}/>
        <Constellation id={id} points={[[36,160,.7],[115,150,.55],[232,60,1.3],[380,60,.7],[344,151,.55],[444,160,1]]}/>
      </> : <>
        <Nectar variant={variant} id={id}/>
        {variant==='welcome' && <><Constellation id={id} points={stars}/><Streams paths={threads}/></>}
        {variant==='honey' && <><Constellation id={id} points={[[1157,446,.6],[1280,428,.7],[1306,579,.65]]}/><Streams paths={[drop]}/></>}
      </>}
    </svg>
  </>
})
