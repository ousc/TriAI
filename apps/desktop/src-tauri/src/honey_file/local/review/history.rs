//! Read only explicitly granted anchors retained in the pinned release.
//! The pinned release, never the grant itself, supplies facts and ordering.
use super::{Deserialize,Evaluator,Excerpt,Key,Member,Nat,Origins,Package,Source,Value,full,json,nat};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    snapshot:String, object:String, choice:String, reason:String, evidence:String,
    quote:Option<Excerpt>,
    #[serde(default)] alternatives:Vec<[String;2]>,
    #[serde(default)] assumptions:Vec<String>,
    #[serde(default)] replacements:Vec<[String;2]>,
    #[serde(default)] changes:Vec<String>,
    #[serde(default)] concepts:Vec<String>,
    #[serde(default)] counters:Vec<String>,
}

fn fact(p:&Package,name:&str,args:&[Nat])->bool{
    p.rows.binary_search(&(name.into(),args.to_vec())).is_ok()
}
fn same_origin(a:&Source,b:&Source)->bool{
    a.1==b.1&&a.2==b.2&&a.3==b.3&&a.4==b.4
}

// Only numbered relations are public Evaluator queries. After R79 proves
// opposition, check the particular permitted event against the same scope
// and visibleAt interval before including its identifier.
fn counter(p:&Package,args:&[Nat;7],id:Nat)->bool{
    let [snap,_,decision,choice,reason,_,_]=args;
    if !fact(p,"reasonStatement",&[id.clone(),decision.clone(),choice.clone(),reason.clone(),Nat::from(0)]){
        return false;
    }
    let active=p.rows.iter().any(|(name,fields)|match fields.as_slice(){
        [ev,scope] if name=="scopeOf"&&ev==&id=>fact(p,"enabledIn",&[snap.clone(),scope.clone()]),
        _=>false,
    });
    active&&p.rows.iter().any(|(name,fields)|match fields.as_slice(){
        [s,valid,known] if name=="asOf"&&s==snap=>p.rows.iter().any(|(name,fields)|match fields.as_slice(){
            [ev,lo,hi,arrived,withdrawn] if name=="envelope"&&ev==&id=>
                lo<=valid&&valid<hi&&arrived<=known&&known<withdrawn,
            _=>false,
        }),
        _=>false,
    })
}

// The exact reason, quote and evidence must share a single byte span
// contained in an applicable document at this snapshot.
fn quote(p:&Package,e:&Evaluator<'_>,args:&[Nat;7],grant:&Excerpt)->Option<Value>{
    let [snap,_,decision,choice,reason,frag,event]=args;
    let lo=Nat::from(grant.start as u64);
    let hi=Nat::from(grant.end as u64);
    let mut matches=p.sources.iter().filter(|s|{
        s.0.0=="directQuote"&&s.0.1==[frag.clone(),reason.clone()]&&s.2==lo&&s.3==hi
    });
    let source=matches.next()?;
    if matches.next().is_some(){return None;}
    let recorded=|name:&str,args:&[Nat]|p.sources.iter().any(|s|
        s.0.0==name&&s.0.1==args&&same_origin(s,source));
    if !recorded("quotedAt",&[event.clone(),frag.clone()])||
        !recorded("reasonStatement",&[event.clone(),decision.clone(),choice.clone(),reason.clone(),Nat::from(1)]){
        return None;
    }
    let mut docs=p.sources.iter().filter_map(|s|match s.0.1.as_slice(){
        [f,doc] if s.0.0=="rangeAtDoc"&&f==frag&&s.1==source.1&&s.2<=lo&&hi<=s.3=>Some(doc),
        _=>None,
    });
    let doc=docs.next()?;
    if docs.any(|other|other!=doc)||!e.member("R55",&[doc.clone(),snap.clone(),Nat::from(1)]).ok()?{
        return None;
    }
    let (_,bytes)=p.objects.iter().find(|(id,_)|id==&source.1)?;
    let text=grant.text(bytes)?;
    if text.trim().is_empty(){return None;}
    Some(json!([doc.to_string(),lo.to_string(),hi.to_string(),grant.sha256,text]))
}

fn event(p:&Package,e:&Evaluator<'_>,origins:&Origins<'_>,key:&Key,m:&Member,a:&Anchor)->Option<Value>{
    let [current,frag,decision]=key;
    let snap=nat(&a.snapshot)?;
    let obj=nat(&a.object)?;
    let choice=nat(&a.choice)?;
    let reason=nat(&a.reason)?;
    let evidence=nat(&a.evidence)?;
    let frozen=|s:&Nat|full(origins,&("candidateAt".into(),
        vec![s.clone(),frag.clone(),decision.clone(),m.item.clone()])).map(|r|r.0);
    if !same_origin(frozen(&snap)?,frozen(current)?)||
        !fact(p,"decisionObject",&[decision.clone(),obj.clone()])||
        !fact(p,"adopted",&[decision.clone(),choice.clone()])||
        !fact(p,"reasonStatement",&[evidence.clone(),decision.clone(),choice.clone(),reason.clone(),Nat::from(1)])||
        !fact(p,"quotedAt",&[evidence.clone(),frag.clone()]){return None;}
    let revision=p.rows.iter().find_map(|(name,fields)|match fields.as_slice(){
        [s,v] if name=="releaseNo"&&s==&snap=>Some(v.to_string()),_=>None,
    })?;
    let args=[snap.clone(),obj.clone(),decision.clone(),choice.clone(),reason.clone(),frag.clone(),evidence];
    let valid=e.member("R80",&args).ok()?&&e.member("R62",&args[..6]).ok()?;
    let state=|n:u64|e.member("R79",&[snap.clone(),decision.clone(),choice.clone(),reason.clone(),n.into()]).ok();
    let polarity=if state(3)?{3}else if state(2)?{2}else if state(1)?{1}else{0};
    let reconsider=e.member("R74",&[snap.clone(),frag.clone(),decision.clone(),obj.clone()]).ok()?;
    let decision_conflict=e.member("R46",&[snap.clone(),decision.clone(),Nat::from(3)]).ok()?;
    let mut counters=Vec::new();
    if polarity==2||polarity==3{
        for event in &a.counters{
            if counter(p,&args,nat(event)?){counters.push(event);}
        }
    }
    let mut alternatives=Vec::new();
    let mut assumptions=Vec::new();
    let mut replacements=Vec::new();
    let mut changes=Vec::new();
    let mut mappings=Vec::new();
    for pair @ [other,why] in &a.alternatives{
        if other!=&a.choice&&e.member("R67",&[snap.clone(),decision.clone(),nat(other)?,nat(why)?]).ok()?{
            alternatives.push(pair);
        }
    }
    for assumption in &a.assumptions{
        if reconsider&&fact(p,"dependsOn",&[decision.clone(),nat(assumption)?])&&
            e.member("R46",&[snap.clone(),nat(assumption)?,Nat::from(2)]).ok()?{assumptions.push(assumption);}
    }
    for pair @ [new,old] in &a.replacements{
        let from=nat(old)?;
        let to=nat(new)?;
        if (fact(p,"rangeAtDoc",&[frag.clone(),from.clone()])||fact(p,"rangeAtDoc",&[frag.clone(),to.clone()]))&&
            e.member("R63",&[snap.clone(),to,from]).ok()?{replacements.push(pair);}
    }
    for change in &a.changes{
        let id=nat(change)?;
        if (fact(p,"baseline",&[id.clone(),snap.clone()])||fact(p,"proposed",&[id.clone(),snap.clone()]))&&
            e.member("R64",&[id,frag.clone(),decision.clone()]).ok()?{changes.push(change);}
    }
    for concept in &a.concepts{
        if e.member("R73",&[snap.clone(),nat(concept)?,obj.clone()]).ok()?{mappings.push(concept);}
    }
    let published=fact(p,"published",&[snap.clone(),m.item.clone()]);
    let rejected=e.member("R68",&[snap.clone(),m.item.clone(),decision.clone()]).ok()?;
    let vote=if published{"published"}else if rejected{"rejected"}else{"proposal"};
    let citation=if valid{a.quote.as_ref().and_then(|q|quote(p,e,&args,q))}else{None};
    Some(json!([revision,args.map(|x|x.to_string()),vote,polarity,valid,reconsider,decision_conflict,
        alternatives,assumptions,replacements,changes,mappings,citation,counters]))
}

pub(super) fn project(p:&Package,e:&Evaluator<'_>,origins:&Origins<'_>,key:&Key,m:&Member,
    anchors:&[Anchor],remaining:&mut usize)->Option<String>{
    if anchors.is_empty()||anchors.len()>32||*remaining==0{return None;}
    let mut entries=Vec::new();
    for a in anchors{
        if let Some(record)=event(p,e,origins,key,m,a){
            if !entries.contains(&record){entries.push(record);}
        }
    }
    if entries.is_empty(){return None;}
    let data=serde_json::to_string(&entries).ok()?;
    *remaining=remaining.checked_sub(serde_json::to_string(&data).ok()?.len())?;
    Some(data)
}
