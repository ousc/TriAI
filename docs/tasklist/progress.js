'use strict';
const $ = id => document.getElementById(id);
const esc = s => String(s ?? '').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const areas = ['基础工程','查询与推理','知识构建','服务与客户端','测试与发布'];
const colors = ['#65849f','#538c7c','#bc8b40','#8373a6','#bc735e'];
const area = id => {const n=Number(id.slice(0,2));return n<=8?0:n<=13?1:n===14||n>=25?4:n===17||n>=23?3:2};
const active=t=>t.id.includes('.');
const group=t=>t.id.slice(0,2);
const kinds=['开发','测试'];
const states=['已完成','进行中','可开工','等前置','受阻'];
const count=(list,s)=>list.filter(t=>t.status===s).length;
const badge=(s,label=s)=>'<span class="badge '+({'已完成':'done','进行中':'doing','受阻':'red','可开工':'done'}[s]||'')+'">'+esc(label)+'</span>';
function totals(list,kind){
  const tasks=list.filter(t=>t.kind===kind),total=tasks.length,done=count(tasks,'已完成');
  const percent=total?100*done/total:0;
  return {kind,total,done,percent,rate:total?percent.toFixed(1)+'%':'—'};
}
const meter=({kind,done,total,percent})=>'<span class="meter'+(kind==='测试'?' testing':'')+'" role="img" aria-label="'+kind+'已完成 '+done+'，共 '+total+'"><i style="width:'+percent+'%"></i></span>';
let model, selected='', category=-1, view='overview', horizontal=false, detailed=false, related=false;
let historyStack=[], changes=new Set(), lastTime='', running=false, timer;
function index(version,data){
  const all=data.tasks, groups=data.groups, tasks=all.filter(active);
  const by=new Map(all.map(t=>[t.id,t]));
  if(!version||!tasks.length||by.size!==all.length||tasks.length!==data.total||count(tasks,'已完成')!==data.done||count(tasks,'可开工')!==data.ready)throw Error('totals');
  const reverse=new Map(all.map(t=>[t.id,[]]));
  for(const t of all){
    if(!/^\d{2}(?:\.\d{2,3})?$/.test(t.id)||!groups[group(t)]||!Array.isArray(t.dev)||
       (active(t)&&!kinds.includes(t.kind))||!t.title||!states.includes(t.status)||!/^[-\w.]+\.md$/.test(t.file))throw Error('card');
    for(const k of t.dev)reverse.get(k).push(t.id);
  }
  const ids=Object.keys(groups).sort();
  const members=new Map(ids.map(m=>[m,all.filter(t=>group(t)===m)]));
  const layers=new Map(),visiting=new Set();
  function depth(k){
    if(layers.has(k))return layers.get(k);
    if(visiting.has(k))throw Error('cycle');
    visiting.add(k);
    const t=by.get(k);
    const d=active(t)?1+Math.max(0,...t.dev.map(depth)):0;
    layers.set(k,d);visiting.delete(k);return d;
  }
  for(const t of all)depth(t.id);
  const recent=(data.recent??[]).slice(0,3);
  for(const item of recent){
    if(typeof item.title!=='string'||typeof item.summary!=='string'||!Array.isArray(item.tasks)||item.tasks.some(id=>!by.has(id)))throw Error('recent');
  }
  return {version,by,groups,tasks,all,ids,reverse,members,layers,recent};
}
const typeMatches=t=>!$('kind').value||(active(t)&&t.kind===$('kind').value);
function matches(t){
  const term=$('q').value.trim().toLowerCase(),state=$('status').value;
  return typeMatches(t)&&(category<0||area(t.id)===category)&&(!state||(active(t)&&t.status===state))&&
    (!term||[t.id,t.title,t.scope,t.goal,model.groups[group(t)].title].join(' ').toLowerCase().includes(term));
}
function direct(m,up){
  return new Set(model.members.get(m).flatMap(t=>up?t.dev:model.reverse.get(t.id)).map(k=>k.slice(0,2)).filter(k=>k!==m));
}
function showRecent(){
  $('recent').hidden=view!=='overview'||!model.recent.length;
  if($('recent').hidden||$('rounds').dataset.version===model.version)return;
  $('rounds').innerHTML=model.recent.map(({title,summary,tasks})=>
    '<article><h3>'+esc(title)+'</h3><p>'+esc(summary)+'</p><div class="bar">'+
    tasks.map(id=>'<button class="num" data-detail="'+id+'" title="'+esc(model.by.get(id).title)+'">'+id+'</button>').join('')+
    '</div></article>').join('');
  $('rounds').dataset.version=model.version;
}
function showSummary(){
  const totalsByKind=kinds.map(kind=>totals(model.tasks,kind));
  const chosen=$('kind').value,state=$('status').value;
  const ts=model.tasks.filter(typeMatches);
  $('summary').innerHTML='<div class="summary"><h2>triAI · 版本感知代码知识库　<span>开发完成率 '+totalsByKind[0].rate+'</span></h2>'+
    '<div class="totals">'+totalsByKind.map(t=>{
      const on=chosen===t.kind;
      return '<button data-kind="'+t.kind+'" aria-pressed="'+on+'" class="'+(on?'on':'')+'">'+
        '<span class="line"><span>'+t.kind+'　<b>'+t.done+' / '+t.total+'</b></span><b>'+t.rate+'</b></span>'+meter(t)+'</button>';
    }).join('')+'</div><div class="counts"><small>'+(chosen||'全部类型')+'</small>'+
    states.filter(s=>s!=='受阻'||state===s||count(ts,s)).map(s=>
      '<button data-state="'+s+'" aria-pressed="'+(s===state)+'" class="'+(s===state?'on':'')+'"><b>'+count(ts,s)+'</b>'+s+'</button>'
    ).join('')+'</div></div><div class="legend">基线 '+(model.all.length-model.tasks.length)+' 项另计</div>';
}
function milestoneStatus(ts){
  if(ts.every(t=>t.status==='已完成'))return badge('已完成');
  for(const s of ['受阻','进行中','可开工']){
    const n=count(ts,s);
    if(n)return badge(s,n+' '+s);
  }
  return badge('等前置');
}
function milestoneProgress(ts){
  return kinds.map(kind=>totals(ts,kind)).filter(t=>t.total).map(t=>
    '<span class="kind-count"><span class="sub"><span>'+t.kind+'　<b>'+t.done+' / '+t.total+'</b></span><span>'+t.rate+'</span></span>'+meter(t)+'</span>'
  ).join('');
}
function render(){
  if(!model)return;
  const {groups,members,ids,tasks,by,layers}=model;
  if(!members.has(selected))selected='';
  const up=selected?direct(selected,true):new Set(),down=selected?direct(selected,false):new Set();
  const overview=view==='overview';
  $('title').textContent=({overview:'任务全览',tasks:'任务清单',layers:'依赖层级'})[view];
  $('hint').textContent=overview?'选择里程碑查看上下游，双击打开任务清单。':view==='tasks'?'选择任务查看前置条件、验收标准和实测记录。':'按最长依赖链分层，选择任务查看直接依赖。';
  document.querySelectorAll('[data-view]').forEach(b=>b.classList.toggle('on',b.dataset.view===view));
  $('cats').innerHTML=['全部方向',...areas].map((x,i)=>'<button data-cat="'+(i-1)+'" class="'+(category===i-1?'on':'')+'">'+(i?'<i class="dot" style="--accent:'+colors[i-1]+'"></i>':'')+x+'</button>').join('');
  const focus=$('focus');
  focus.hidden=!selected;
  if(selected){
    focus.innerHTML='<b>'+selected+'　'+esc(groups[selected].title)+'</b><div class="bar"><button class="pill" data-related>'+ (related?'显示全部':'仅看相关')+'</button><button class="pill primary" data-detail="'+selected+'">查看'+(by.has(selected)?'基线':' '+members.get(selected).length+' 项任务')+'</button><button class="pill" data-clear>取消聚焦</button></div>';
  }
  showRecent();
  showSummary();
  const sections=new Map();
  let shown=0;
  function add(k,html){if(!sections.has(k))sections.set(k,[]);sections.get(k).push(html)}
  if(overview){
    for(const m of ids){
      const ts=members.get(m).filter(typeMatches),hits=ts.filter(matches);
      const rel=m===selected?'当前':up.has(m)&&down.has(m)?'双向关联':up.has(m)?'上游':down.has(m)?'下游':'';
      if(!hits.length||(selected&&related&&!rel))continue;
      shown+=hits.filter(active).length;
      const baseline=by.has(m),note=baseline?badge('已完成','基线'):milestoneStatus(ts);
      const progress=baseline?'<span class="sub">已完成</span>':milestoneProgress(ts);
      const matchInfo=hits.length<ts.length?'<span class="more">匹配 '+hits.length+' 项</span>':'';
      const links=detailed?'<span class="more">直接上游 '+(Array.from(direct(m,true)).sort().join(' · ')||'无')+
        '<br>直接下游 '+(Array.from(direct(m,false)).sort().join(' · ')||'无')+'</span>':'';
      add(area(m),'<button style="--accent:'+colors[area(m)]+'" class="card '+(selected?(m===selected?'selected':!rel?'dim':''):'')+
        (ts.some(t=>changes.has(t.id))?' new':'')+'" data-group="'+m+'" aria-pressed="'+(m===selected)+'">'+
        '<span class="cardtop"><span class="num">'+m+'</span><strong>'+esc(groups[m].title)+'</strong>'+
        (rel?badge('进行中',rel):note)+'</span>'+progress+matchInfo+links+'</button>');
    }
  }else{
    for(const t of tasks.filter(matches)){
      shown++;
      const m=group(t),blocked=t.dev.filter(k=>by.get(k).status!=='已完成');
      const readiness=t.status==='已完成'?'':blocked.length?' · 尚缺 '+blocked.length+' 项前置':' · 前置已满足';
      add(view==='layers'?layers.get(t.id):m,'<button class="card '+(changes.has(t.id)?'new':'')+'" style="--accent:'+colors[area(m)]+'" data-detail="'+t.id+'">'+
        '<span class="cardtop"><span class="num">'+t.id+'</span><strong>'+esc(t.title)+'</strong>'+badge(t.status)+'</span>'+
        '<span class="sub"><span>'+t.kind+readiness+'</span><span>'+model.reverse.get(t.id).length+' 项下游</span></span>'+
        (detailed?'<span class="more">前置任务　'+(t.dev.join(' · ')||'无')+'<br>'+esc(t.evidence)+'</span>':'')+'</button>');
    }
  }
  const board=$('board'),left=board.scrollLeft;
  board.className=horizontal?'horizontal':'';
  board.innerHTML=[...sections.keys()].sort((a,b)=>a-b).map(k=>{
    const list=sections.get(k), name=overview?areas[k]:view==='layers'?'第 '+k+' 层':k+'　'+groups[k].title;
    return '<section class="level"><h3>'+esc(name)+' <small>'+list.length+(overview?' 个里程碑':' 项')+'</small></h3><div class="grid">'+list.join('')+'</div></section>'
  }).join('')||'<div class="empty">当前条件下没有任务<button class="pill" data-reset>清除筛选</button></div>';
  board.scrollLeft=left;
  $('meta').textContent='显示 '+shown+' / '+tasks.length+' 项任务　·　'+ids.length+' 个里程碑　·　数据版本 '+model.version.slice(0,8);
}
function row(id){
  const t=model.by.get(id);
  return '<button class="row" data-detail="'+id+'"><span class="num">'+id+'</span><span class="name">'+esc(t.title)+'</span>'+badge(t.status,(active(t)?t.kind:'基线')+' · '+t.status)+'</button>'
}
function section(title,list){return list.length?'<h3>'+title+' · '+list.length+'</h3>'+list.map(row).join(''):''}
function detail(id,refresh=false){
  const d=$('drawer'),t=model.by.get(id),g=model.groups[id],top=d.scrollTop;
  if(!t&&!g){d.close();return}
  if(!refresh&&historyStack.at(-1)!==id)historyStack.push(id);
  $('back').hidden=historyStack.length<=1;
  $('crumb').textContent=t?'任务 '+id:'里程碑 '+id;
  const heading=t?t.title:g.title;
  let body='<h2>'+esc(heading)+'</h2>';
  if(t){
    const label=active(t)?t.kind:'基线';
    body+=badge(t.status,label+' · '+t.status)+'<h3>实测记录</h3><p class="evidence">'+esc(t.evidence)+'</p><h3>验收标准</h3><p>'+esc(t.acceptance||t.goal)+'</p>';
    if(t.steps)body+='<h3>实施步骤</h3><p>'+esc(t.steps)+'</p>';
    body+='<h3>负责范围</h3><p>'+esc(t.scope)+'</p>'+section('前置任务',t.dev)+section('直接下游',model.reverse.get(id));
  }else{
    const members=model.members.get(id),hits=members.filter(matches);
    body+=section('匹配任务',hits.map(t=>t.id))+section('其余任务',members.filter(t=>!hits.includes(t)).map(t=>t.id));
  }
  body+='<div class="links"><a target="_blank" href="'+esc((t||g).file)+'">原始任务卡</a><a target="_blank" href="verification-log.md">验证日志</a><a target="_blank" href="verification-gaps.md">验证缺口</a></div>';
  $('detail').innerHTML=body;
  if(!d.open)d.showModal();
  d.scrollTop=refresh?top:0;
}
function focusGroup(m){
  const anchor=document.querySelector('[data-group="'+m+'"]')?.getBoundingClientRect().top;
  selected=m;related=false;render();
  const el=document.querySelector('[data-group="'+m+'"]');
  if(el){
    el.focus({preventScroll:true});
    if(anchor>=90&&anchor<innerHeight)window.scrollBy(0,el.getBoundingClientRect().top-anchor);
    else el.scrollIntoView({block:'center'});
  }
}
function route(){
  if(!model)return;
  const tag=location.hash.slice(1);
  view=tag==='layers'?'layers':['tasks','ready','dev','tests','test'].includes(tag)?'tasks':'overview';
  reset();
  if(tag==='ready')$('status').value='可开工';
  if(tag==='dev')$('kind').value='开发';
  if(tag==='tests'||tag==='test')$('kind').value='测试';
  render();
  if(/^s\d\d$/.test(tag)&&model.groups[tag.slice(1)]){focusGroup(tag.slice(1));detail(tag.slice(1))}
  else if(model.by.has(tag))detail(tag);
}
function reset(){category=-1;$('q').value='';$('status').value='';$('kind').value='';selected='';related=false}
document.addEventListener('click',e=>{
  const b=e.target.closest('button');if(!b||!model)return;
  const p=b.dataset;
  if(p.detail)return detail(p.detail);
  if(p.group){
    if(selected===p.group)return detail(p.group);
    return focusGroup(p.group);
  }
  if(p.view){view=p.view;selected='';related=false;history.replaceState(null,'','#'+view)}
  else if(p.cat!==undefined)category=Number(p.cat);
  else if(p.state){$('status').value=$('status').value===p.state?'':p.state;selected='';related=false}
  else if(p.kind){$('kind').value=$('kind').value===p.kind?'':p.kind;selected='';related=false}
  else if(p.axis||p.size){if(p.axis)horizontal=p.axis==='h';else detailed=p.size==='long';
    for(const x of b.parentElement.children)x.classList.toggle('on',x===b)}
  else if('clear' in p){selected='';related=false}
  else if('related' in p)related=!related;
  else if('reset' in p)reset();
  else return;
  render();
  if(p.kind||p.state){
    const field=p.kind?'kind':'state';
    document.querySelector('#summary [data-'+field+'="'+p[field]+'"]')?.focus({preventScroll:true});
  }
});
$('drawer').addEventListener('close',()=>{historyStack=[]});
$('drawer').addEventListener('click',e=>{if(e.target===$('drawer')&&e.clientX<$('drawer').getBoundingClientRect().left)$('drawer').close()});
$('close').onclick=()=>$('drawer').close();
$('back').onclick=()=>{historyStack.pop();detail(historyStack.at(-1))};
$('q').oninput=$('status').onchange=$('kind').onchange=()=>{selected='';related=false;render()};
window.addEventListener('hashchange',route);
document.addEventListener('keydown',e=>{
  if($('drawer').open)return;
  if(e.key==='/'&&e.target!==$('q')){e.preventDefault();$('q').focus()}
  if(e.key==='Escape'){reset();render()}
});
function schedule(){
  clearTimeout(timer);
  const delay=Number($('rate').value);
  if(delay)timer=setTimeout(refresh,delay*1000);
}
function refresh(){
  if(running)return;
  running=true;clearTimeout(timer);
  const stamp=$('stamp'),s=document.createElement('script');
  stamp.textContent='正在刷新';let received=false;
  window.triAIProgress=(version,data)=>{
    if(document.currentScript!==s)return;
    if(version!==model?.version){
      let next;
      try{next=index(version,data)}catch(error){console.error(error);return}
      const previous=model;
      changes=new Set(previous?next.tasks.filter(t=>JSON.stringify(previous.by.get(t.id))!==JSON.stringify(t)).map(t=>t.id):[]);
      model=next;
      if(!previous)route();
      else{
        if(selected&&!next.groups[selected]){selected='';related=false}
        const top=window.scrollY;render();
        if($('drawer').open)detail(historyStack.at(-1),true);
        window.scrollTo(0,top);
      }
    }
    received=true;
  };
  function finish(){
    clearTimeout(timeout);s.remove();running=false;
    stamp.className=received?'':'err';
    if(received){
      lastTime=new Date().toLocaleTimeString('zh-CN',{hour12:false});stamp.textContent='已读取 '+lastTime;
    }else{
      stamp.textContent=lastTime?'数据未更新 · '+lastTime:model?'内置快照':'数据不可用';
      if(!model&&$('summary').children.length)stamp.textContent='静态进度';
    }
    schedule();
  }
  s.onload=s.onerror=finish;
  const timeout=setTimeout(()=>{s.onload=s.onerror=null;finish()},10000);
  s.src='progress-data.js?v='+Date.now();document.head.append(s);
}
$('reload').onclick=refresh;$('rate').onchange=schedule;
document.addEventListener('visibilitychange',()=>{if(!document.hidden&&$('rate').value!=='0')refresh()});
const snapshot=$('snapshot');
if(snapshot){
  try{
    model=index(snapshot.dataset.version,JSON.parse(snapshot.textContent));
    route();
  }catch(error){console.error(error);model=null}
}
refresh();
