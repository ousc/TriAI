//! Project the exact per-import surface. The build coordinator supplies
//! visible syntax captures and independently authorizes the resulting rows.
//! No raw slot, file path or editable VerifiedCalls is a capability.
use super::{Capture as Workspace, Directory, Exports, Invocation, Language, Manifest, Observed,
    Target, unique, verify_calls};
use crate::{
    arkts::imports::{NamedCall,Origin,Verified},
    compiler::delivery::{Delivery,Error},
    contract::{Analyzer,Checked,Input,Report,location},
    imports::{Key as ExportKey,Trace},
    projection::{emit,gap},
    publish::{Capture,Key,Value::{Id,Scalar}},
    workspace::capture::File,
};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};
use triai_core::package::{Nat,identity_key};

/// One build target only. The installation, never the compiler dump, supplies
/// syntax captures for R05-visible files and the permitted outbound slots of
/// this source module. A slot registered elsewhere is not an import grant.
pub struct NamedContext<'a> {
    pub workspace:&'a Workspace,
    pub manifest:&'a Manifest,
    pub version:&'a str,
    pub dependencies:&'a [Exports],
    pub visible:&'a BTreeMap<File,Capture>,
    pub exposed:&'a BTreeSet<String>,
}

struct Surface<'a> {
    syntax:&'a Capture,
    tag:String,
    file:Key,
    locations:location::File<'a>,
}

impl<'a> Surface<'a> {
    fn open(ctx:&NamedContext<'a>,file:&File)->Result<Self,Error> {
        let syntax=ctx.visible.get(file).ok_or(Error::MissingInputs)?;
        let bytes=ctx.workspace.source(file.slot.as_deref(),&file.path).ok_or(Error::Stale)?;
        let tag=serde_json::to_string(&(&file.slot,&file.path)).map_err(|_|Error::Stale)?;
        let blob=identity_key(&[format!("{:x}",Sha256::digest(bytes))]);
        if syntax.producer!="triai-syntax" || syntax.version.len()!=64 ||
            !syntax.version.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())
            || syntax.bytes!=bytes || syntax.object.0!="blob" || syntax.object.1!=blob {
            return Err(Error::Stale)
        }
        let file=("file".into(),identity_key(&[&tag,&blob]));
        let locations=location::File::new(1.into(),bytes,&(bytes.len() as u64).into()).map_err(|_|Error::Stale)?;
        Ok(Self{syntax,tag,file,locations})
    }

    fn at(&self,span:&Range<usize>,role:&str)->Result<Key,Error>{
        let (local,_)=self.locations.occurrence(&1.into(),0.into(),span.clone(),role,0).map_err(|_|Error::Stale)?;
        let expected=("occurrence".to_owned(),identity_key(&[&self.tag,&self.syntax.object.1,&local]));
        let found=unique(self.syntax.facts.iter().filter(|f|f.name=="rangeAt" && f.span==*span &&
            matches!(f.values.as_slice(),[Id(pos),Id(_),Scalar(_),Scalar(_)] if pos==&expected)));
        let [Id(_),Id(file),Scalar(lo),Scalar(hi)]=found.ok_or(Error::MissingInputs)?.values.as_slice()
            else{return Err(Error::Stale)};
        if file!=&self.file || *lo!=Nat::from(span.start as u64) || *hi!=Nat::from(span.end as u64)
            || span.is_empty(){return Err(Error::Stale)}
        Ok(expected)
    }

    fn call(&self,target:&Target)->Result<(Key,Key),Error>{
        let site=self.at(&target.site,"call")?;
        let reference=self.at(&target.reference,"ref")?;
        let one=|name:&str|unique(self.syntax.facts.iter().filter(|f|f.name==name
            && matches!(f.values.first(),Some(Id(k)) if k==&site)));
        let role=one("tokenRole").ok_or(Error::MissingInputs)?;
        let name=one("calleeName").ok_or(Error::MissingInputs)?;
        if role.span!=target.site || name.span!=target.reference
            || !matches!(role.values.as_slice(),[Id(_),Scalar(k)] if *k==Nat::from(3))
            || !matches!(name.values.as_slice(),[Id(_),Id(r)] if r==&reference) {
            return Err(Error::Stale)
        }
        Ok((site,reference))
    }
}

#[derive(Default)]
struct Dictionary {
    ids:BTreeMap<Key,Nat>,
    keys:BTreeMap<Nat,Key>,
}
impl Dictionary {
    fn intern(&mut self,key:Key)->Nat{
        if let Some(id)=self.ids.get(&key){return id.clone()}
        let id=Nat::from(self.ids.len() as u64+256);
        self.keys.insert(id.clone(),key.clone());
        self.ids.insert(key,id.clone());
        id
    }
}

struct Rows(Report);
impl Analyzer for Rows{
    fn analyze(&self,_:&Input<'_>)->Report{
        self.0.clone()
    }
}

fn check(ctx:&NamedContext<'_>,file:&File,report:Report,dict:&Dictionary)->Result<(Checked,Capture),Error>{
    let slot=file.slot.as_deref();
    let bytes=ctx.workspace.source(slot,&file.path).ok_or(Error::Stale)?;
    let target=ctx.manifest.options.get("target").ok_or(Error::MissingInputs)?;
    let input=Input{workspace:ctx.workspace.snapshot(),slot,bytes,language:Language::Cangjie,
        path:&file.path,target,producer:"cjc-frontend",version:ctx.version};
    let checked=input.run(&Rows(report)).map_err(Error::Contract)?;
    let source=Capture::language(&checked,&input.workspace.fingerprint(),target,bytes.to_vec(),&dict.keys)
        .map_err(Error::Package)?;
    Ok((checked,source))
}

fn lexical(dict:&mut Dictionary,report:&mut Report,(scope,file):(Key,Key),position:Nat,
    spelling:&str,at:&Range<usize>,is_reference:bool)->Nat{
    let scope=dict.intern(scope);
    let name=dict.intern(("name".into(),identity_key(&[spelling])));
    let space=dict.intern(("namespace".into(),identity_key(&["value"])));
    emit(report,at,"scopeFile",vec![scope.clone(),dict.intern(file)]);
    emit(report,at,"lexical",vec![position.clone(),scope.clone(),u64::from(is_reference).into()]);
    emit(report,at,"spelling",vec![position,name,space]);
    scope
}

/// Authenticate the original collection and then the exact cross-file
/// projection independently. Approve only after checking build membership,
/// syntax bundle, selected dependency receipts and CJO digests for this run.
pub fn project_named(
    ctx:NamedContext<'_>,observed:Observed<'_>,
    authorize:impl FnOnce(&Invocation,&[u8])->bool,
    lookup:impl FnMut(Directory<'_>,&str)->Result<Option<[u8;32]>,crate::projection::Error>,
    approve:impl FnOnce(&[u8])->bool,
)->Result<Delivery,Error>{
    let file=observed.file;
    let caller=Surface::open(&ctx,file)?;
    let checked=verify_calls(ctx.workspace,ctx.manifest,ctx.version,observed,authorize,
        lookup,ctx.dependencies).map_err(Error::Projection)?;
    let modules=checked.modules;
    let mut captures=modules.captures;
    let mut report=Report{diagnostics:modules.diagnostics,..Report::default()};
    let mut others=BTreeMap::<File,Report>::new();
    let mut surfaces=BTreeMap::new();
    let mut dict=Dictionary::default();
    let mut imports=Vec::new();
    let mut named=Verified::default();
    let mut bound=Vec::new();
    let mut exported=BTreeSet::new();
    let fingerprint=ctx.workspace.snapshot().fingerprint();
    for t in &checked.targets {
        let dependency=File{slot:Some(t.origin.slot.clone()),path:t.declaration_file.clone()};
        if !ctx.exposed.contains(&t.origin.slot) || !ctx.visible.contains_key(&dependency){
            gap(&mut report,&t.reference,"import outside visible target");
            continue;
        }
        let surface=match surfaces.entry(dependency.clone()){
            std::collections::btree_map::Entry::Occupied(v)=>v.into_mut(),
            std::collections::btree_map::Entry::Vacant(v)=>{
                let source=Surface::open(&ctx,&dependency)?;
                if source.syntax.version!=caller.syntax.version{return Err(Error::Stale)}
                let evidence=unique(ctx.dependencies.iter().filter(|d|d.invocation==t.declaration_invocation
                    && d.native_sha256==t.declaration_native_sha256 && d.slot==t.origin.slot
                    && d.path==dependency.path && d.artifact==t.origin.sha256)).ok_or(Error::MissingInputs)?;
                captures.extend(evidence.captures.iter().map(|c|Capture{object:c.object.clone(),bytes:c.bytes.clone(),
                    producer:c.producer.clone(),version:c.version.clone(),facts:vec![]}));
                v.insert(source)
            }
        };
        let (site,reference)=caller.call(t)?;
        let declaration=surface.at(&t.declaration,"decl")?;
        let local=std::str::from_utf8(&caller.syntax.bytes[t.reference.clone()]).map_err(|_|Error::Stale)?;
        let original=t.import.end.checked_sub(t.name.len()).ok_or(Error::Stale)?..t.import.end;
        if caller.syntax.bytes.get(original.clone())!=Some(t.name.as_bytes()) ||
            surface.syntax.bytes.get(t.declaration.clone())!=Some(t.name.as_bytes()){return Err(Error::Stale)}
        let exposed=t.alias.clone().unwrap_or_else(||original.clone());
        let reference_id=dict.intern(reference.clone());
        let declaration_id=dict.intern(declaration.clone());
        let route=vec![
            Origin{file:file.clone(),name:original,exposed},
            Origin{file:dependency.clone(),name:t.declaration.clone(),exposed:t.declaration.clone()},
        ];
        if named.origins.insert(reference_id.clone(),route).is_some(){return Err(Error::Stale)}
        imports.push(Trace{span:t.reference.clone(),reference:reference_id.clone(),local_name:local.into(),
            path:vec![ExportKey{slot:t.origin.slot.clone(),module:t.package.clone(),name:t.name.clone()}],
            declaration:declaration_id.clone()});
        named.calls.insert(reference_id.clone(),NamedCall{site,reference:reference.clone(),
            declaration:declaration.clone(),span:t.site.clone()});
        bound.push(t);
        if t.alias.is_some() || local!=t.name {
            gap(&mut report,&t.reference,"alias requires explicit spelling resolution");
            continue;
        }
        // No parent edge to the entire dependency file: the export surface
        // exposes exactly this declaration to exactly the verified use.
        let scope=|role:&str,key:&Key|("scope".into(),identity_key(&[
            "cjc-import/1",fingerprint.as_str(),role,key.1.as_str(),
        ]));
        let from=lexical(&mut dict,&mut report,(scope("use",&reference),caller.file.clone()),
            reference_id,local,&t.reference,true);
        let dep=others.entry(dependency).or_default();
        let outer=scope("export",&declaration);
        let to=if exported.insert(declaration_id.clone()) {
            let id=lexical(&mut dict,dep,(outer,surface.file.clone()),
                declaration_id.clone(),&t.name,&t.declaration,false);
            emit(dep,&t.declaration,"exported",vec![declaration_id.clone()]);
            emit(dep,&t.declaration,"staticMethod",vec![declaration_id]);
            id
        }else{dict.intern(outer)};
        emit(&mut report,&t.import,"scopeLink",vec![from,1.into(),to]);
    }
    let mut checked_rows=Vec::new();
    for (dep,rows) in others {
        let (checked,capture)=check(&ctx,&dep,rows,&dict)?;
        checked_rows.push((dep.slot,dep.path,checked));
        captures.push(capture);
    }
    let (checked,source)=check(&ctx,file,report,&dict)?;
    let dep_rows=checked_rows.iter().map(|(slot,path,c)|(slot,path,&c.report().facts)).collect::<Vec<_>>();
    let routes=named.calls.iter().collect::<Vec<_>>();
    let raw=serde_json::to_vec(&("triai-cjc-named/1",&fingerprint,&file.slot,&file.path,
        modules.invocation,modules.native_sha256,modules.lock_sha256,&caller.syntax.version,
        &bound,dict.keys.iter().collect::<Vec<_>>(),routes,&checked.report().facts,dep_rows))
        .map_err(|_|Error::Stale)?;
    if !approve(&raw){return Err(Error::Unauthorized)}
    let lock=ctx.workspace.source(file.slot.as_deref(),b"cjpm.lock").ok_or(Error::Stale)?;
    let lock_hash=format!("{:x}",Sha256::digest(lock));
    captures.push(Capture{object:("blob".into(),identity_key(&[lock_hash])),bytes:lock.to_vec(),
        producer:"cjc-frontend".into(),version:ctx.version.into(),facts:vec![]});
    let mut facts=source.facts.clone();
    for capture in &captures {facts.extend(capture.facts.iter().cloned());}
    for fact in &mut facts {fact.span=0..raw.len();}
    let hash=format!("{:x}",Sha256::digest(&raw));
    captures.push(Capture{object:("compiler".into(),identity_key(&["cjc-named",&fingerprint,&hash])),
        bytes:raw,producer:"cjc-frontend".into(),version:ctx.version.into(),facts});
    captures.push(source);
    Ok(Delivery{checked,captures,imports,named})
}
