import React,{useEffect} from 'react'
import book from './delphi.webp'
import art from './prophets.webp'
import {Button} from '../../components/ui/Button'
export default function Splash({close}:{close:()=>void}){
 useEffect(()=>{let t=setTimeout(close,7700);function key(e:KeyboardEvent){if(['Escape','Enter',' '].includes(e.key))close()}window.addEventListener('keydown',key);return()=>{clearTimeout(t);window.removeEventListener('keydown',key)}},[])
 return <div className="splash" aria-label="开场动画" onClick={close}>
 <svg className="crest" viewBox="0 0 800 660" xmlns="http://www.w3.org/2000/svg">
 <defs>
 <radialGradient id="sun"><stop stopColor="#fffad8"/><stop offset=".28" stopColor="#fdc452"/><stop offset="1" stopColor="#d7750c" stopOpacity="0"/></radialGradient>
 <linearGradient id="au" x2=".4" y2="1"><stop stopColor="#fff6b7"/><stop offset=".5" stopColor="#e9ad55"/><stop offset="1" stopColor="#a2692a"/></linearGradient>
 <path id="leaf" d="M400 42 C468 89 565 61 580 183 C633 152 697 184 736 138 Q742 260 629 314 Q686 310 714 285 Q676 404 571 401 Q603 424 635 415 Q592 489 498 478 Q473 546 400 585 Q327 546 302 478 Q208 489 165 415 Q197 424 229 401 Q124 404 86 285 Q114 310 171 314 Q58 260 64 138 C103 184 167 152 220 183 C235 61 332 89 400 42Z"/>
 <clipPath id="bloom"><use href="#leaf"/></clipPath>
 <radialGradient id="vignette"><stop offset=".64" stopColor="white"/><stop offset="1" stopColor="white" stopOpacity="0"/></radialGradient>
 <mask id="dream"><ellipse cx="400" cy="301" rx="286" ry="197" fill="url(#vignette)"/></mask>
 <clipPath id="iris"><circle cx="400" cy="325" r="0"><animate attributeName="r" values="0;90;360;390" begin="1.87s" dur="1.45s" fill="freeze"/></circle></clipPath>
 <linearGradient id="veil" x2="0.7" y2="1"><stop stopColor="#fffde6"/><stop offset=".47" stopColor="#f9ce77" stopOpacity=".56"/><stop offset="1" stopColor="#f2bd69" stopOpacity=".89"/></linearGradient>
 <g id="wing" stroke="#f8d494" strokeLinejoin="round">
 <path d="M-5 -2 C-19 -27 -52 -57 -74 -43 C-94 -25 -64 -10 -45 -8 L-5 1 Z" fill="url(#veil)" strokeWidth="2"/>
 <path d="M-6 0 C-32 -6 -68 -13 -60 5 Q-44 25 -6 0Z" fill="url(#veil)" strokeWidth="1.8"/>
 <g stroke="#684420" fill="none" strokeWidth="1.3"><path d="M-7 -2L-29 -16L-43 -32L-69 -43 M-29 -16L-52 -19L-76 -33 M-52 -19L-43 -32 M-35 -17L-40 -8 M-43 -32L-39 -37 M-58 -38L-66 -26L-62 -13 M-9 0L-34 2L-55 -2 M-39 2L-50 10 M-29 2L-30 -4 M-35 2L-34 10"/></g></g>
 <g id="bee" strokeLinecap="round">
 {[-1,1].map(k=><g key={k} transform={'scale('+k+' 1)'}><path d="M-5 -13Q-7 -28 -16 -26 M-6 -6L-19 -13L-22 -19 M-9 1L-19 4L-25 11 M-6 8L-16 15L-15 24" fill="none" stroke="#ffdc9a" strokeWidth="2"/>
 <circle cx="-16" cy="-26" r="1.9" fill="#f5ce86"/>
 <g><use href="#wing"/><animateTransform attributeName="transform" type="scale" values="1 .94;.9 .25;1 .94" dur=".123s" repeatCount="indefinite"/></g></g>)}
 <g stroke="#f6ce7c" strokeWidth="1.4" fill="#30243a"><path d="M0 32 Q-14 22 -10 6 Q0 -1 10 6 Q14 22 0 32Z"/><circle cy="-12" r="8"/><ellipse cy="0" rx="12" ry="11" fill="url(#au)"/></g>
 <path d="M-10 10 Q0 17 10 10 L10 15 Q0 21 -10 15Z M-9 19 Q0 25 9 19 L6 24 Q0 27 -6 24Z" fill="#ffd778"/>
 {[-1,1].map(k=><g key={k} transform={'scale('+k+' 1)'}><ellipse cx="6" cy="-13" rx="3.1" ry="4.2" fill="#171223" stroke="#f2c576"/><circle cx="5" cy="-15" r="1.2" fill="white"/><path d="M1 -6Q14 1 3 6Q7 0 1 -6" fill="#4a2e24"/></g>)}
 <path d="M0 -6L2 0L0 6L-2 0Z" fill="#fff8ce"/></g>
 </defs>
 <g className="orbit" fill="none" stroke="url(#au)">{[245,257,268].map((r,i)=><circle key={r} cx="400" cy="314" r={r} strokeDasharray={i==1?'2 12':'400 68 290 62'} opacity={.9-i*.23}/>)}</g>
 <g mask="url(#dream)" opacity="0"><image href={book} x="107" y="-288" width="1172" height="781" preserveAspectRatio="none"/><animate attributeName="opacity" values="0;1;1;0" keyTimes="0;.18;.72;1" dur="2.85s" fill="freeze"/></g>
 <g clipPath="url(#iris)"><use href="#leaf" fill="#0b1428" stroke="url(#au)" strokeWidth="6"/><g clipPath="url(#bloom)"><image href={art} x="-367" y="48" width="1100" height="619" preserveAspectRatio="xMidYMid slice"/><path fill="#091326" d="M222 420Q400 521 578 420L540 630H220Z"/></g><use href="#leaf" stroke="url(#au)" strokeWidth="2" fill="none"/>
 {[-1,1].map(s=><g key={s} transform={'translate(400 0) scale('+s+' 1)'} fill="none" stroke="#e4b66f" opacity=".9">{Array.from({length:9},(_,i)=><path key={i} d={'M176 '+(240+i*12)+'Q'+(308-i*7)+' 260 '+(331-i*4)+' '+(156+i*12)}/>)}</g>)}
 </g>
 <circle cx="400" cy="338" r="4" fill="url(#sun)"><animate attributeName="r" begin="1.52s" dur="1.35s" values="0;172;30" fill="freeze"/></circle>
 <g><path d="M0 -17Q-18 7 0 10Q18 7 0 -17" fill="url(#au)"/><animateMotion dur="1.6s" path="M400 160V338" keyPoints="0;0;1" keyTimes="0;.72;1" calcMode="linear" fill="freeze"/><animate attributeName="opacity" values="0;0;1;1;0" dur="1.7s" keyTimes="0;.6;.68;.94;1" fill="freeze"/></g>
 {Array.from({length:42},(_,i)=>{let a=i*2.4,l=240+i%7*19;return <path key={i} fill="#ffe29c" d="M0 -6L1 0L5 1L1 2L0 7L-1 2L-6 1L-1 0Z" opacity="0"><animateMotion begin={1.57+i*.014+'s'} dur="2s" path={'M400 338 q'+(Math.cos(a)*l*.8)+' '+(Math.sin(a)*l*.7-70)+' '+(Math.cos(a)*l)+' '+(Math.sin(a)*l)} fill="freeze"/><animate attributeName="opacity" values="0;1;.24;.9;.1" dur={2+i%4*.36+'s'} begin={1.6+i*.014+'s'} repeatCount="indefinite"/></path>})}
 <g><use href="#bee"><animateTransform attributeName="transform" type="scale" values=".35;1.1;.92;.74;.64" dur="4.5s" fill="freeze"/></use><animateMotion path="M100 435C-19 177 389 430 400 117C401 116 401 116 400 117C465 -25 757 161 679 347S251 696 141 378S339 21 400 48" dur="4.5s" keyTimes="0;.23;.34;.55;.78;1" keyPoints="0;.211;.211;.42;.72;1" calcMode="linear" fill="freeze"/></g>
 {[1,-1].map(sign=><g key={sign} transform={'translate(400 373) scale('+sign+' 1)'} fill="none" stroke="#fff2af" strokeWidth="1.7">
 {Array.from({length:6},(_,i)=><path key={i} d={'M0 0 Q26 '+(-28-i*6)+' 69 '+(-20-i*9)+' T'+(134+i*24)+' '+(-54-i*27)} pathLength="1" strokeDasharray="1" strokeDashoffset="1" opacity="0">
 <animate attributeName="stroke-dashoffset" values="1;0;0" dur="1.5s" begin={3.1+i*.105+'s'} fill="freeze"/>
 <animate attributeName="opacity" values="0;.95;.85;0" dur="1.64s" begin={3.1+i*.105+'s'} fill="freeze"/>
 </path>)}</g>)}
 <text x="400" y="512" textAnchor="middle" fontFamily="Georgia,serif" fontSize="54" fill="#ffda8a" opacity="0">TriAI<animate attributeName="opacity" begin="4.35s" dur="1s" values="0;1" fill="freeze"/></text>
 </svg><div className="skip"><Button type="button">跳过开场</Button></div></div>
}
