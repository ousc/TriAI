//! Match the separately authenticated native SDK trace to the normalized
//! sidecar. A module name is meaningful only together with its mount slot.
use super::{Capture,File,Manifest,delivery};
use crate::{contract::Diagnostic,imports::Key};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};

type Id=[u8;32];
type Result<T>=std::result::Result<T,delivery::Error>;
use delivery::Error::{MissingInputs,Stale};

#[derive(Deserialize)]
struct Native {
    format:String,
    input:String,
    invocation:Id,
    #[serde(rename="importSidecar")]
    sidecar:Id,
    imports:Inventory,
    calls:Vec<Call>,
}
#[derive(Deserialize)]
struct Call {
    reference:Option<Range<usize>>,
    declaration:Option<Declaration>,
}
#[derive(Deserialize)]
struct Declaration {
    source_key:String,
    source_digest:Id,
    name:Range<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory { format:String,routes:Vec<Route>,gaps:Vec<Gap> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gap { span:Range<usize>,reason:String }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    span:Range<usize>,reference:u64,declaration:u64,terminal:Range<usize>,path:Vec<Step>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    key:Key,revision:String,tree:String,path:Vec<u8>,digest:Id,scope:u64,
}
#[derive(Deserialize)]
struct Sidecar { invocation:Id,events:Vec<crate::projection::Record<Event>> }
#[derive(Deserialize)]
enum Event { Import(Import),Export(Export) }
#[derive(Deserialize)]
struct Import {
    reference:u64,local_scope:u64,local_name:String,dynamic:bool,search:Vec<Key>,compiler_target:u64,
}
#[derive(Deserialize)]
struct Export {
    key:Key,revision:String,scope:u64,visible:bool,public:bool,target:Target,
}
#[derive(Deserialize)]
enum Target { Declaration(u64), Forward(Key) }

pub(super) fn registered(workspace:&Capture, manifest:&Manifest) -> Result<BTreeMap<(String,String),Vec<u8>>> {
    let rows:Vec<(String,String,String)>=manifest.options.get("arkts.entries")
        .and_then(|s|serde_json::from_str(s).ok()).ok_or(MissingInputs)?;
    if rows.len()>4096 {return Err(Stale);}
    let mut entries=BTreeMap::new();
    for (slot,module,path) in rows {
        if workspace.snapshot().dependency(&slot).is_none() || module.trim().is_empty()
            || module.contains('\0') || !path.ends_with(".ets") || path.contains(['\\','\0',':'])
            || path.split('/').any(|p| matches!(p,""|"."|"..") || p.eq_ignore_ascii_case(".git"))
            || entries.insert((slot,module),path.into_bytes()).is_some()
        {return Err(Stale);}
    }
    Ok(entries)
}

pub(crate) fn check_receipt(native:&[u8],raw:&[u8],workspace:&Capture,file:&File,manifest:&Manifest)
    ->Result<Vec<Diagnostic>>
{
    let native:Native=serde_json::from_slice(native).map_err(|_|Stale)?;
    let sidecar:Sidecar=serde_json::from_slice(raw).map_err(|_|Stale)?;
    let source=workspace.source(file.slot.as_deref(),&file.path).ok_or(MissingInputs)?;
    let text=std::str::from_utf8(source).map_err(|_|Stale)?;
    if native.format!="triai-arkts-program/1" || native.imports.format!="triai-arkts-imports/1"
        || native.invocation!=sidecar.invocation || native.sidecar!=Id::from(Sha256::digest(raw))
        || native.input!=format!("sha256:{:x}",Sha256::digest(source))
    {return Err(Stale);}
    let entries=registered(workspace,manifest)?;
    let mut calls=BTreeMap::new();
    for call in native.calls {
        if let Some(r)=call.reference {
            if calls.insert((r.start,r.end),call.declaration).is_some() {return Err(Stale);}
        }
    }
    let mut known=BTreeMap::new();
    let mut uses=BTreeMap::new();
    let mut scopes=BTreeSet::new();
    for item in sidecar.events {
        match item.event {
            Event::Export(e)=>{
                if !e.visible || !e.public || !scopes.insert(e.scope)
                    || known.insert(e.key.clone(),e).is_some() {return Err(Stale);}
            }
            Event::Import(i)=>{
                if i.dynamic || text.get(item.span.clone())!=Some(i.local_name.as_str())
                    || uses.insert(i.reference,(item.span,i)).is_some() {return Err(Stale);}
            }
        }
    }
    let mut hits=BTreeSet::new();
    let mut seen=BTreeSet::new();
    let mut checked=BTreeMap::new();
    let mut remaining=65536usize;
    for route in native.imports.routes {
        remaining=remaining.checked_sub(route.path.len()).ok_or(Stale)?;
        let (span,query)=uses.remove(&route.reference).ok_or(Stale)?;
        let pos=(span.start,span.end);
        let first=route.path.first().ok_or(Stale)?;
        if span!=route.span || !seen.insert(pos) || route.path.len()>64
            || query.compiler_target!=route.declaration || scopes.contains(&query.local_scope)
            || query.search.as_slice()!=std::slice::from_ref(&first.key)
        {return Err(Stale);}
        let mut visited=BTreeSet::from([file.clone()]);
        for (i,step) in route.path.iter().enumerate() {
            let key=&step.key;
            let target=File{slot:Some(key.slot.clone()),path:step.path.clone()};
            if !visited.insert(target.clone()) ||
                entries.get(&(key.slot.clone(),key.module.clone()))!=Some(&target.path)
            {return Err(Stale);}
            let revision=workspace.snapshot().dependency(&key.slot).ok_or(MissingInputs)?;
            let bytes=workspace.source(Some(&key.slot),&target.path).ok_or(MissingInputs)?;
            let (digest,pin)=checked.entry(target).or_insert_with(||{
                let sdk=bytes.strip_prefix(&[239,187,191]).unwrap_or(bytes);
                (Id::from(Sha256::digest(bytes)),format!("sha256:{:x}",Sha256::digest(sdk)))
            });
            if revision.commit!=step.revision || revision.tree!=step.tree || *digest!=step.digest
                || manifest.external.get(&format!("declaration:{}",key.module))!=Some(&*pin)
            {return Err(Stale);}
            let export=known.get(key).ok_or(Stale)?;
            hits.insert(key.clone());
            if step.scope!=export.scope || step.revision!=export.revision {return Err(Stale);}
            match (&export.target,route.path.get(i+1)) {
                (Target::Forward(next),Some(actual)) if next==&actual.key=>{},
                (Target::Declaration(decl),None) if *decl==route.declaration=>{
                    if route.terminal.is_empty() || bytes.get(route.terminal.clone()).is_none() {return Err(Stale);}
                    if let Some(call)=calls.get(&pos) {
                        let call=call.as_ref().ok_or(Stale)?;
                        let source_key:Vec<String>=serde_json::from_str(&call.source_key).map_err(|_|Stale)?;
                        let expected=vec!["arkts".to_string(),key.slot.clone(),step.revision.clone(),
                            step.tree.clone(),serde_json::to_string(&step.path).map_err(|_|Stale)?];
                        if source_key!=expected || call.source_digest!=step.digest || call.name!=route.terminal {
                            return Err(Stale);
                        }
                    }
                }
                _=>return Err(Stale),
            }
        }
    }
    if !uses.is_empty() || hits.len()!=known.len() {return Err(Stale);}
    native.imports.gaps.into_iter().map(|g|{
        if g.span.is_empty() || text.get(g.span.clone()).is_none() || g.reason.trim().is_empty()
            || seen.contains(&(g.span.start,g.span.end)) {return Err(Stale);}
        Ok(Diagnostic{span:g.span,message:g.reason})
    }).collect()
}
