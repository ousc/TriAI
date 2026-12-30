// Draw the complete directed projection without hiding weaker edges behind stronger ones.
import {readFileSync, writeFileSync, mkdirSync} from 'node:fs'
import {join} from 'node:path'
import {createRequire} from 'node:module'
import {execFileSync} from 'node:child_process'
const [source, out, status='verified']=process.argv.slice(2)
const data=JSON.parse(readFileSync(source))
const map=new Map(), names=new Set()
for (const e of data.edges) if(e.status===status){
  const key=JSON.stringify([e.source,e.target])
  const row=map.get(key)??{source:e.source,target:e.target,n:0,groups:0,ids:[]}
  row.n+=e.total??e.supports.length
  row.groups++
  row.ids.push(...e.supports.map(i=>data.indices?.[i]??i))
  map.set(key,row)
  names.add(e.source);names.add(e.target)
}
const nodes=[...names].sort(), size=24, left=338, top=167, w=left+size*nodes.length+338, h=top+size*nodes.length+78
const rows=[...map.values()].sort((a,b)=>b.n-a.n)
const palette=['#2761b8','#078277','#8459bd','#b36431','#527398'], groups=new Map()
const esc=x=>String(x).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;')
const num=i=>String(i+1).padStart(2,'0')
const group=name=>name.split('_')[0]
for(const name of nodes) if(!groups.has(group(name)))groups.set(group(name),palette[groups.size%palette.length])
let svg='<svg xmlns="http://www.w3.org/2000/svg" width="'+w+'" height="'+h+'" font-family="-apple-system, BlinkMacSystemFont, sans-serif" fill="#182a3c"><rect width="100%" height="100%" fill="#fafbfc"/>'
function text(x,y,t,font=14,color='#203448',weight=450,anchor='start'){
 svg+='<text x="'+x+'" y="'+y+'" text-anchor="'+anchor+'" font-size="'+font+'" font-weight="'+weight+'" fill="'+color+'">'+esc(t)+'</text>'
}
function rect(x,y,w,h,fill,rx=0){svg+='<rect x="'+x+'" y="'+y+'" width="'+w+'" height="'+h+'" rx="'+rx+'" fill="'+fill+'"/>'}
const muted='#5c7082', rule='#dce4e9', green='#067869', right=w-302
text(36,42,'TriAI   /   ARCHITECTURE     +     '+data.release.slice(0,12),13,green,650)
text(36,89,'跨仓依赖矩阵',32,'#122638',680)
text(278,87,({verified:'已核验静态关系',candidate:'待核验关系'})[status]??status,17,muted)
text(w-40,86,data.repositories.length+' 仓库     /     '+nodes.length+' 个涉及仓库     /     '+rows.length+' 对有向关系',17,'#203448',550,'end')
rect(36,112,w-72,1,rule)
text(36,149,'使用方',14,muted,600)
text(303,149,'提供方 →',13,muted,500,'end')
text(right,149,'涉及记录最多的仓对',14,muted,600)
const extent=nodes.length*size
rect(left,top,extent,extent,'white')
for(const [i,name] of nodes.entries()){
 const x=left+size*i,y=top+size*i, color=groups.get(group(name))
 if(i%2===0)rect(left,y,extent,size,'#f1f5f8')
 if(i===0||group(name)!==group(nodes[i-1])){rect(x,top,1,extent,rule);rect(left,y,extent,1,rule)}
 rect(34,y+4,3,size-8,color,1)
 text(46,y+17,num(i),12,color,620)
 text(74,y+17,name,13.4,'#23394c',510)
 text(x+12,149,num(i),12,color,620,'middle')
 rect(x+9,y+9,6,6,'#d4dfe6',2)
}
for(const {source:a,target:b,n} of rows){
 const x=left+size*nodes.indexOf(b)+12,y=top+size*nodes.indexOf(a)+12
 const radius=3.3+6*Math.sqrt(n/rows[0].n)
 svg+='<circle cx="'+x+'" cy="'+y+'" r="'+radius+'" fill="'+groups.get(group(a))+'"><title>'+esc(a+' → '+b+' · '+n)+'</title></circle>'
}
for(const [i,r] of rows.slice(0,Math.min(9,Math.floor(extent/78))).entries()){
 const y=top+78*i
 const a=nodes.indexOf(r.source),b=nodes.indexOf(r.target),color=groups.get(group(r.source))
 text(right,y+14,num(a)+' → '+num(b),13,color,650)
 text(w-40,y+14,r.n+' 条',13,muted,550,'end')
 text(right,y+34,r.source,13,'#26394d',550)
 text(right,y+52,'→ '+r.target,13,muted)
 rect(right,y+64,260,3,'#e1e8ee',1)
 rect(right,y+64,260*r.n/rows[0].n,3,color,1)
}
text(36,h-32,'横列编号对应左侧仓库。圆点越大，该方向的记录越多。空白仅代表当前筛选下没有记录。',14,muted)
text(w-40,h-32,'SOURCE ONLY',12,green,650,'end')
svg+='</svg>'
mkdirSync(out,{recursive:true})
const path=join(out,'matrix-'+status)
writeFileSync(path+'.svg',svg)
writeFileSync(path+'.json',JSON.stringify({release:data.release,status,nodes,rows,notRepresented:data.repositories.filter(x=>!names.has(x.repo))}))
const require=createRequire(import.meta.url)
const {chromium}=require(require.resolve('playwright',{paths:[process.cwd(),execFileSync('npm',['root','-g'],{encoding:'utf8'}).trim()]}))
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||undefined})
try {
 const page=await browser.newPage({viewport:{width:w,height:h},deviceScaleFactor:1.5})
 await page.setContent('<body style="margin:0">'+svg+'</body>')
 await page.screenshot({path:path+'.png'})
} finally { await browser.close() }
