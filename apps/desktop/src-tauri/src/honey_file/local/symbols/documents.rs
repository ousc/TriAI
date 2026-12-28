//! Explicit document excerpts for an already authorized symbol. Text comes
//! from the original byte range. A title, path or matching token is not a link.
use super::{Deserialize,Digest,Evaluator,Nat,ObjectId,Sha256,Value,json,number};
use triai_core::package::{Package,identity_key};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    snapshot:String,fragment:String,sha256:String,
    heading:Option<[String;2]>,
    linked_at:Option<String>,
    #[serde(default)] proofs:Vec<(String,Vec<String>)>,
    #[serde(default)] candidates:Vec<[String;3]>,
}
fn key<'a>(p:&'a Package,id:&Nat,kind:&str)->Option<&'a str>{
    p.dictionary.iter().find(|(n,k,_)|n==id&&k==kind).map(|(_,_,k)|k.as_str())
}
fn clean(text:&str)->bool{
    !text.trim().is_empty()&&!text.chars().any(|c|c.is_control()&&!matches!(c,'\n'|'\t'|'\r'))
}
fn fact(p:&Package,name:&str,args:&[Nat])->bool{
    p.rows.binary_search(&(name.into(),args.to_vec())).is_ok()
}
struct Excerpt {
    document:String,revision:String,doc:Nat,anchor:String,lo:Nat,hi:Nat,text:String,
}
fn excerpt(p:&Package,frag:&Nat,sha:&str)->Option<Excerpt>{
    let mut spans=p.sources.iter().filter(|s|s.0.0=="rangeAtDoc"&&s.0.1.first()==Some(frag));
    let (_,object,lo,hi,_)=spans.next()?;
    if spans.next().is_some(){return None;}
    let mut docs=p.rows.iter().filter(|(name,args)|name=="rangeAtDoc"&&args.first()==Some(frag));
    let doc=docs.next()?.1.get(1)?;
    if docs.next().is_some(){return None;}
    let canonical=key(p,doc,"document")?;
    let [document,revision,digest]:[String;3]=serde_json::from_str(canonical).ok()?;
    if !clean(&document)||!clean(&revision)||document.len()>4096||revision.len()>1024||
        canonical!=identity_key(&[&document,&revision,&digest])||object!=&ObjectId::Name(digest.clone()){return None;}
    let raw=&p.objects.iter().find(|(id,_)|id==object)?.1;
    if format!("{:x}",Sha256::digest(raw))!=digest{return None;}
    let bytes=raw.get(usize::try_from(&lo.0).ok()?..usize::try_from(&hi.0).ok()?)?;
    if bytes.len()>16384||format!("{:x}",Sha256::digest(bytes))!=sha{return None;}
    let text=std::str::from_utf8(bytes).ok()?;
    let fragment=key(p,frag,"fragment")?;
    let [_,anchor,_,_]:[String;4]=serde_json::from_str(fragment).ok()?;
    if !clean(text)||(!anchor.is_empty()&&!clean(&anchor))||anchor.len()>1024||
        fragment!=identity_key(&[canonical,&anchor,&lo.to_string(),&hi.to_string()]){return None;}
    Some(Excerpt{document,revision,doc:doc.clone(),anchor,lo:lo.clone(),hi:hi.clone(),text:text.to_owned()})
}
fn heading(p:&Package,body:&Excerpt,grant:&[String;2])->Option<Value>{
    let id=number(&grant[0])?;
    let h=excerpt(p,&id,&grant[1])?;
    if h.doc!=body.doc||h.lo>body.lo||h.anchor.is_empty()||h.text.len()>2048{return None;}
    let token=identity_key(&[&h.anchor]);
    if !p.rows.iter().any(|(name,args)|match args.as_slice(){
        [d,a,target] if name=="sectionAnchor"&&d==&body.doc&&target==&id=>
            key(p,a,"anchor")==Some(token.as_str()),_=>false,
    }){return None;}
    // Reject a stale heading when another section starts before this fragment.
    for (name,args) in &p.rows{
        if name!="sectionAnchor"||args.first()!=Some(&body.doc){continue;}
        let other=args.get(2)?;
        if other==&id{continue;}
        if p.sources.iter().any(|s|s.0.0=="rangeAtDoc"&&s.0.1.first()==Some(other)&&
            s.2>=h.lo&&s.2<=body.lo){return None;}
    }
    Some(json!([h.anchor,h.text]))
}
fn record(p:&Package,e:&Evaluator<'_>,obj:&Nat,g:&Grant)->Option<Value>{
    let snap=number(&g.snapshot)?;
    let frag=number(&g.fragment)?;
    let span=excerpt(p,&frag,&g.sha256)?;
    let doc=&span.doc;
    let member=|relation:&str,args:&[&Nat]|e.member(relation,&args.iter().map(|v|(*v).clone()).collect::<Vec<Nat>>()).ok();
    let state=if member("R55",&[doc,&snap,&Nat::from(1)])?{1}
        else if member("R55",&[doc,&snap,&Nat::from(0)])?{0}
        else if member("R55",&[doc,&snap,&Nat::from(2)])?{2}else{return None};
    let mut linked=member("R36",&[&frag,obj])?;
    let mut proofs=Vec::new();
    for relation in ["R56","R57"]{
        if member(relation,&[&snap,&frag,obj])?{
            linked=true;
            proofs.push(json!([relation,[g.snapshot,g.fragment,obj.to_string()]]));
        }
    }
    // An older explicit mention justifies showing the historical text. It
    // must never be promoted to a mention in the selected snapshot.
    let mut prior=None;
    if let Some(old)=&g.linked_at{
        let prior_snap=number(old)?;
        if prior_snap!=snap&&member("R56",&[&prior_snap,&frag,obj])?{
            linked=true;
            prior=Some(old);
        }
    }
    if g.proofs.len()>64||g.candidates.len()>64{return None;}
    for (relation,fields) in &g.proofs{
        let args=fields.iter().map(|s|number(s)).collect::<Option<Vec<_>>>()?;
        let authorized=match (relation.as_str(),args.as_slice()){
            ("R58"|"R73",[s,_,o])=>s==&snap&&o==obj,
            ("R59",[s,claim,_])=>s==&snap&&g.proofs.iter().any(|(name,values)|{
                if name!="R61"||values.len()!=4||values[0]!=g.snapshot||values[1]!=g.fragment||
                    values[3]!=claim.to_string(){return false;}
                number(&values[2]).is_some_and(|label|member("R61",&[s,&frag,&label,claim])==Some(true))
            }),
            ("R60",[s,f,o,_])=>s==&snap&&f==&frag&&o==obj,
            ("R61",[s,f,_,_])=>s==&snap&&f==&frag,
            ("R62",[s,o,_,_,_,f])=>s==&snap&&o==obj&&f==&frag,
            ("R63",[s,new,old])=>s==&snap&&(new==doc||old==doc),
            ("R64",[c,f,_])=>f==&frag&&["baseline","proposed"].iter().any(|name|
                fact(p,name,&[c.clone(),snap.clone()])),
            ("R75",[c,f,o])=>f==&frag&&o==obj&&fact(p,"baseline",&[c.clone(),snap.clone()]),
            _=>false,
        };
        if authorized&&e.member(relation,&args).ok()?{
            linked|=matches!(relation.as_str(),"R60"|"R62"|"R75");
            proofs.push(json!([relation,fields]));
        }
    }
    if !linked{return None;}
    let mut candidates=Vec::new();
    for [task,item,claim] in &g.candidates{
        let t=number(task)?;
        let i=number(item)?;
        let c=number(claim)?;
        if !fact(p,"candidateAt",&[snap.clone(),frag.clone(),c.clone(),i.clone()])||
            !fact(p,"taskInput",&[t.clone(),frag.clone()])||!fact(p,"candidateItem",&[t,i.clone(),c.clone()]){continue;}
        let status=if member("R68",&[&snap,&i,&c])?{"rejected"}
            else if fact(p,"published",&[snap.clone(),i]){"published"}else{"candidate"};
        candidates.push(json!([item,claim,status]));
    }
    let title=g.heading.as_ref().and_then(|h|heading(p,&span,h));
    Some(json!([g.snapshot,doc.to_string(),span.document,span.revision,g.fragment,span.lo.to_string(),
        span.hi.to_string(),span.text,title,state,prior,proofs,candidates]))
}
pub(super) fn project(p:&Package,e:&Evaluator<'_>,obj:&Nat,grants:&[Grant],remaining:&mut usize)->Vec<Value>{
    let mut rows=Vec::new();
    if grants.len()>32{return rows;}
    let mut seen=std::collections::BTreeSet::new();
    for g in grants{
        let Some(result)=record(p,e,obj,g) else{continue};
        if !seen.insert((&g.snapshot,&g.fragment)){continue;}
        let size=result.to_string().len();
        if size>*remaining{continue;}
        *remaining-=size;
        rows.push(result);
    }
    rows
}
