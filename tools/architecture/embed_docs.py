"""Add bidirectional frozen sources to the design preview's existing markdown reader.

Run with CLIENT.html DOCS_LINKS.json REPOS.json. This intentionally only touches the
preview bundle with the audited reader signature, never a production app build.
"""
import argparse
import json
import os
from pathlib import Path
from urllib.parse import urlsplit

START = '/*TriAI inline sources*/'
END = '/*end TriAI inline sources*/'

# This bundle already contains Kokonut AI Inline Citations (dx). HAST positions
# address rendered blocks; lineMap restores original numbers after :::en removal.
JS = r"""
const atlasDocRecords=__ROWS__
function atlasSources(doc){
  const out=new Map()
  for(const [id,row] of atlasDocRecords.entries()){
    for(const flip of [false,true]){
      const [here,there]=flip?[row.b,row.a]:[row.a,row.b]
      if(here.file!=='docs/'+doc.name||here.repo!=='cangjie_spec')continue
      if(doc.lines.slice(here.line-1,here.end).join('\n')!==here.text)continue
      if(here===row.b&&row.a.file===row.b.file&&row.a.line===row.b.line)continue
      if(!out.has(here.line))out.set(here.line,[])
      out.get(here.line).push({id:'ref-'+id+'-'+Number(flip),site:there.file.split('/').pop().replace(/^Chapter_(\d+)_.+\.md$/,'第 $1 章')+' · L'+there.line,
        title:(flip?'被引用 · ':'')+row.claim,url:there.url,snippet:there.repo+' @ '+there.commit.slice(0,8)+' · '+there.text,here,there})
    }
  }
  return out
}
function AtlasReferences({list,jump,translated}){
  const [open,setOpen]=C.useState(false)
  const source=list.find(s=>s.id===open)
  const dest=source?.there
  const doc=dest&&dest.repo==='cangjie_spec'&&eB.find(d=>'docs/'+d.name===dest.file&&d.lines.slice(dest.line-1,dest.end).join('\n')===dest.text)
  const anchor=doc&&doc.parts.find(p=>p.line<=dest.line&&p.end>=dest.line)
  const go=()=>{
    jump(anchor.id)
    requestAnimationFrame(()=>{
      const ref=document.querySelector('.pages [data-evidence-line="'+dest.line+'"]')
      if(!ref)return
      ref.scrollIntoView({block:'center'})
      ref.animate([{backgroundColor:'#fff1bb'},{backgroundColor:'transparent'}],{duration:2000})
    })
  }
  return K.jsxs('span',{className:'paragraph-cite','data-evidence-line':list[0].here.line,children:[
    translated&&K.jsx('small',{children:'英文原文'}),
    K.jsx(dx,{className:source?'mdCite evidence-open':'mdCite',sources:list,parts:list.map(s=>({text:'',cite:[s.id]})),
      onNavigate:key=>setOpen(prev=>prev===key?false:key)}),
    source&&K.jsxs('span',{className:'doc-evidence',children:[
      K.jsx('button',{'aria-label':'关闭来源',onClick:()=>setOpen(false),children:'×'}),
      K.jsx('strong',{children:source.title}),
      K.jsx('small',{children:'来源版本 · '+source.here.repo+' @ '+source.here.commit.slice(0,8)+' · L'+source.here.line}),
      translated&&K.jsx('span',{children:source.here.text}),
      K.jsx('small',{title:dest.commit,children:dest.repo+' / '+dest.file+' @ '+dest.commit.slice(0,8)+' · L'+dest.line+(dest.end===dest.line?'':'–'+dest.end)}),
      K.jsx('span',{className:'doc-evidence-text',children:dest.text}),
      anchor&&K.jsx('button',{className:'doc-jump',onClick:go,children:'在文档中定位'}),
      K.jsx('a',{href:dest.url,target:'_blank',rel:'noopener noreferrer',children:'查看原文 ↗'})
    ]})
  ]})
}
function atlasAttach(part,doc){
  return ()=>tree=>{
    const points=doc.sources
    const positions=part.lineMap
    const blocks=[]
    function walk(node,parent){
      for(const child of node.children||[])walk(child,node)
      if(node.position&&['p','li','h1','h2','h3','h4','h5','h6','pre','table'].includes(node.tagName)){
        blocks.push({node,parent,start:node.position.start.line,end:node.position.end.line})
      }
    }
    walk(tree)
    for(const line of points.keys()){
      if(line<part.line||line>part.end)continue
      const idx=positions.indexOf(line)
      const shown=idx<0?positions.filter(l=>l<line).length:idx+1
      const block=blocks.find(b=>b.start<=shown&&b.end>=shown)||blocks.filter(b=>b.end<=shown).at(-1)
      const item={type:'element',tagName:'atlas-ref',properties:{line,translated:idx<0},children:[]}
      if(!block)tree.children.push(item)
      else if(['pre','table'].includes(block.node.tagName)){
        const siblings=block.parent.children
        siblings.splice(siblings.indexOf(block.node)+1,0,item)
      }else block.node.children.push(item)
    }
  }
}
for(const doc of eB)doc.sources=atlasSources(doc)
"""
CSS = """
.markdown .paragraph-cite{margin-left:.25em;white-space:normal}
.markdown .paragraph-cite .mdCite{display:inline}
.markdown .paragraph-cite .mdCite>p{margin:0}
.paragraph-cite small{font-size:12px;color:#667489}
.paragraph-cite .doc-evidence{display:block;color:var(--ink,#26374d);background:#f6f8fc;margin:.65em 0;padding:12px 16px;border-radius:10px;font-size:14px;font-weight:400;line-height:1.7;overflow-wrap:anywhere;text-indent:0}
.doc-evidence small,.doc-evidence-text{display:block;margin:5px 0}
.doc-evidence-text{white-space:pre-wrap;max-height:240px;overflow:auto}
.doc-evidence button:first-child{float:right;padding:0 6px;cursor:pointer;font-size:20px}
.doc-evidence .doc-jump,.doc-evidence a{font-size:13px;cursor:pointer;color:#285eae;margin-right:18px}
"""

def pack(links, inventory):
    repos={r['name']:r['url'].removesuffix('.git') for r in inventory['repositories']}
    def endpoint(row, left):
        repo, path, commit, line, last, text=[row[k] for k in (
            ['source','from','sourceCommit','line','sourceLastLine','text'] if left else
            ['target','to','targetCommit','endLine','targetLastLine','targetText'])]
        base=repos[repo]
        if urlsplit(base).scheme!='https' or not 1<=line<=last or len(commit)!=40:
            raise ValueError('unbound citation')
        return dict(repo=repo,file=path,commit=commit,line=line,end=last,text=text,
                    url=f'{base}/blob/{commit}/{path}#L{line}')
    return [dict(a=endpoint(r,True),b=endpoint(r,False),claim=r['resource'].replace('条款实现 · ', '对应实现 · ', 1))
            for r in links if r['status']=='verified' and r['kind'] in ('doccode','docs')]

def update(client, records):
    data=json.dumps(records,ensure_ascii=False,separators=(',',':')).replace('<','\\u003c')
    body=START+JS.replace('__ROWS__',data)+END
    hide='.paragraph-cite .evidence-open [role=tooltip]{display:none}'
    if hide not in client:
        client=client.replace('/*$vite$:1*/</style>',hide+'/*$vite$:1*/</style>')
    if START in client:
        return client[:client.index(START)]+body+client[client.index(END)+len(END):]
    for before,after in [
        ('function oKe({body:e,all:t,doc:n,jump:r})',body+'function oKe({body:e,all:t,doc:n,jump:r,part:section})'),
        ('s.body+=i+', 's.lineMap??=[],s.lineMap.push(r+1),s.body+=i+'),
        ('K.jsx(oKe,{doc:d,body:e.body,','K.jsx(oKe,{doc:d,part:e,body:e.body,'),
        ('className:`markdown`,children:K.jsx(IHe,{skipHtml:!0,remarkPlugins:[dGe],components:{',
         'className:`markdown`,children:K.jsx(IHe,{skipHtml:!0,remarkPlugins:[dGe],rehypePlugins:[atlasAttach(section,n)],components:{"atlas-ref":props=>K.jsx(AtlasReferences,{list:n.sources.get(Number(props.line)),jump:r,translated:props.translated}),'),
        ('/*$vite$:1*/</style>',CSS+'/*$vite$:1*/</style>')]:
        if client.count(before)!=1:
            raise ValueError('unexpected preview reader version: '+before)
        client=client.replace(before,after)
    return client

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for k in ('client','links','repos'):
        parser.add_argument(k,type=Path)
    args=parser.parse_args()
    records=pack(json.loads(args.links.read_bytes()),json.loads(args.repos.read_bytes()))
    text=update(args.client.read_text(),records)
    temp=args.client.with_suffix('.tmp-inline')
    with temp.open('x') as stream:
        stream.write(text)
    os.replace(temp,args.client)
    print(len(records),'verified relationships')
