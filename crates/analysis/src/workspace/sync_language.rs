//! Verified grammar bundle -> checked byte spans -> detached language facts.
//! Replay reads the archived object and runs the same pinned parser. A call
//! name is a syntax observation; it does not identify a resolved declaration.
use super::{
    capture::{Capture,File},
    sync::Failure,
    sync_build::{Producer,Scope,Source,Unit,file_id},
};
use crate::{
    contract::{Language,Owner,Report},
    grammar::Tool,
    publish::{self,Fact,Policy},
    symbols::Key,
};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},sync::{Arc,Mutex}};
use triai_core::package::{self,EvidenceVerifier,Nat,ObjectId,Package,identity_key};

pub mod documents;
mod symbols;
pub use symbols::{Symbol, SymbolRole};
mod index;
pub use index::{SourceIndex, SourceUpdate};

const NAME:&str="triai-syntax";
const TARGET:&str="git-syntax/1";
pub(super) fn file_key(path:&str,blob:&str)->publish::Key{
    ("file".into(),identity_key(&[path,blob]))
}
fn language(file:&File)->Option<Language>{
    if file.path.ends_with(b".cj"){Some(Language::Cangjie)}
    else if file.path.ends_with(b".ets"){Some(Language::ArkTs)}
    else{None}
}

// A Markdown or structural path must be explicitly listed by the host. It can contribute
// inventory and clause evidence, never parser witnesses.
fn document(file:&File)->bool{file.path.ends_with(b".md") || super::capture::structural_path(&file.path)}
pub struct Languages{
    tool:Arc<Tool>,
    files:Vec<File>,
    empty:Option<EmptyFiles>,
}
// Owned by one first-build invocation only. A file without any syntax rows
// previously needed no second parser process. Preserve that property without
// treating absence in an externally supplied archive as proof.
#[derive(Clone,Default)]
pub(super) struct EmptyFiles(Arc<Mutex<BTreeMap<String,String>>>);

pub(super) struct Registration {
    tool:Arc<Tool>,
    files:Vec<File>,
}
impl Registration {
    pub(super) fn structural_inputs(&self)->Option<Arc<[File]>>{
        self.files.iter().any(|f|super::capture::structural_path(&f.path)).then(||self.files.clone().into())
    }
    pub(super) fn default_profile(&self, inputs:&triai_core::workspace::Inputs)->bool {
        !self.files.iter().any(document) && default_profile(inputs, &self.tool)
    }
    pub(super) fn verifier(&self,authorized:impl Fn()->bool+Send+Sync+'static)->SyntaxVerifier{
        SyntaxVerifier::new(self.tool.clone(),self.files.clone(),authorized)
    }
    pub(super) fn matches(&self,verifier:&SyntaxVerifier)->bool{
        Arc::ptr_eq(&self.tool,&verifier.tool) && self.files.len()==verifier.allowed.len()+verifier.documents.len()
            && self.files.iter().all(|file|file_id(file).ok().is_some_and(|name|
                if document(file){verifier.documents.contains(&name)}else{verifier.allowed.get(&name).copied()==language(file)}))
    }
}

fn default_profile(inputs:&triai_core::workspace::Inputs,tool:&Tool)->bool {
    inputs.producer == NAME && (inputs.coverage.as_slice() == b"tracked-languages/1" || super::capture::structural_profile(&inputs.coverage))
        && inputs.configuration == identity_key(&["default",tool.digest()]).as_bytes()
}

impl Languages{
    pub(super) fn registration(&self)->Registration{
        Registration{tool:self.tool.clone(),files:self.files.clone()}
    }
    pub fn new(tool:Arc<Tool>,files:Vec<File>)->Self{Self{tool,files,empty:None}}
    pub(super) fn first(tool:Arc<Tool>,files:Vec<File>)->(Self,EmptyFiles){
        let empty=EmptyFiles::default();
        (Self{tool,files,empty:Some(empty.clone())},empty)
    }
}

// Local 1 is the file. Each occurrence key contains the local file ID,
// byte endpoints, role and ordinal. Qualify both by path and blob when
// leaving this adapter; no local integer becomes a global identity.
#[derive(Default)]
struct Keys(BTreeMap<Nat,String>);
impl Keys{
    fn intern(&mut self,key:Key)->Nat{
        let n=Nat::from(self.0.len() as u64+256);
        if let Key::Occurrence(value)=key{self.0.insert(n.clone(),value);}
        n
    }
}

impl Producer for Languages{
    fn inventory(&self)->bool{true}
    fn policy(&self)->Policy{
        Policy{versions:[(NAME.into(),(self.tool.digest().into(),Owner::Language))].into()}
    }
    fn units(&self,_:&Capture)->Result<Vec<Unit>,Failure>{
        self.files.iter().map(|file|{
            if !document(file){language(file).ok_or(Failure::Invalid)?;}
            Ok(Unit{id:file_id(file)?,source:file.clone(),producer:NAME.into(),scope:Scope::Bytes})
        }).collect()
    }
    fn facts(&mut self,src:Source<'_>,cancelled:&dyn Fn()->bool)->Result<Vec<Fact>,Failure>{
        if src.unit.id!=file_id(&src.unit.source)? || src.unit.producer!=NAME ||
            !self.files.contains(&src.unit.source){return Err(Failure::Unauthorized)}
        if document(&src.unit.source){
            if src.bytes.contains(&0)||std::str::from_utf8(src.bytes).is_err(){return Err(Failure::Invalid)}
            return Ok(Vec::new())
        }
        let mut keys=Keys::default();
        let checked=self.tool.analyze(src.capture,&src.unit.source,TARGET,1.into(),
            |key|keys.intern(key),||!cancelled()).map_err(|_|if cancelled(){Failure::Cancelled}else{Failure::Build})?;
        let path=&src.unit.id;
        let digest=&src.blob.1;
        if !checked.report().diagnostics.is_empty() {
            // A parser recovery in a tracked file does not invalidate its
            // archived bytes. Keep fileIn/byteSize, never publish recovered
            // anchors. A closed api-slot build must still reject diagnostics.
            let inputs = src.capture.snapshot().inputs();
            if !default_profile(inputs, &self.tool) {
                return Err(Failure::Build);
            }
            // Unlike a clean empty file, replay this one independently.
            return Ok(Vec::new());
        }
        let mut ids=BTreeMap::from([(Nat::from(1),file_key(path,digest))]);
        for (n,key) in keys.0{
            ids.insert(n,("occurrence".into(),identity_key(&[path,digest,&key])));
        }
        let observation=publish::Capture::language(&checked,&src.capture.snapshot().fingerprint(),
            TARGET,src.bytes.to_vec(),&ids).map_err(|_|Failure::Build)?;
        if observation.object!=src.blob{return Err(Failure::Build)}
        if let Some(empty)=self.empty.as_ref().filter(|_|observation.facts.is_empty()){
            empty.0.lock().map_err(|_|Failure::Build)?.insert(path.clone(),digest.clone());
        }
        Ok(observation.facts)
    }
}

#[derive(PartialEq,Eq,Ord,PartialOrd)]
struct Witness{
    site:String,
    role:Role,
    lo:Nat,
    hi:Nat,
}
#[derive(PartialEq,Eq,Ord,PartialOrd)]
enum Role{Range,Call,Callee(String)}

fn witnesses(report:Report,keys:&Keys)->Option<BTreeSet<Witness>>{
    // Only a successfully decoded report can reach this point. A diagnostic
    // permits zero syntax witnesses, including on exhaustive offline replay.
    if !report.diagnostics.is_empty(){return Some(BTreeSet::new())}
    let mut records=BTreeSet::new();
    for ((table,args),span) in report.facts{
        let lo=Nat::from(span.start as u64);
        let hi=Nat::from(span.end as u64);
        let site=keys.0.get(args.first()?)?.clone();
        let role=match (table.as_str(),args.as_slice()){
            ("rangeAt",[_,file,a,b]) if *file==Nat::from(1) && *a==lo && *b==hi=>Role::Range,
            ("tokenRole",[_,k]) if *k==Nat::from(3)=>Role::Call,
            ("calleeName",[_,r])=>Role::Callee(keys.0.get(r)?.clone()),
            _=>return None,
        };
        records.insert(Witness{site,role,lo,hi});
    }
    Some(records)
}

fn dictionary(p:&Package,id:&Nat,kind:&str)->Option<Vec<String>>{
    let mut entries=p.dictionary.iter().filter(|(n,_,_)|n==id);
    let (_,k,key)=entries.next()?;
    if k!=kind || entries.next().is_some(){return None}
    let values:Vec<String>=serde_json::from_str(key).ok()?;
    (identity_key(&values)==*key).then_some(values)
}

// A parser replay proves a position in a byte sequence. A separate fileIn
// observation must bind it to the approved path, slot and archived object.
// The lookup is independent of the parser memo (same bytes, different files).
fn bound_file(p:&Package,path:&str,blob:&str,object:&Nat)->Option<Nat>{
    let key=file_key(path,blob);
    let mut files=p.dictionary.iter().filter(|(_,k,v)|k==&key.0 && v==&key.1);
    let file=&files.next()?.0;
    if files.next().is_some(){return None}
    let start=p.rows.partition_point(|(name,_)|name.as_str()<"fileIn");
    let mut bindings=p.rows[start..].iter().take_while(|r|r.0=="fileIn")
        .filter(|r|r.1.get(1)==Some(file));
    if let Some((_,args))=bindings.next(){
        let [_,_,path_id,blob_id]=args.as_slice() else{return None};
        let [tag]:[String;1]=dictionary(p,path_id,"path")?.try_into().ok()?;
        if bindings.next().is_some() || blob_id!=object || tag!=path{
            return None
        }
    }else{
        // Previously published syntax-only releases have no build inventory.
        // Never fall back for an incomplete inventory or mixed-producer input.
        if p.dictionary.iter().any(|(_,kind,_)|!matches!(kind.as_str(),"blob"|"file"|"occurrence")) ||
            p.rows.iter().any(|(table,_)|!matches!(table.as_str(),"rangeAt"|"tokenRole"|"calleeName")){
            return None
        }
    }
    Some(file.clone())
}

fn anchored(p:&Package,position:&Nat,file:&Nat,span:Option<(&Nat,&Nat)>)->bool{
    let start=p.rows.partition_point(|(name,args)|name.as_str()<"rangeAt" ||
        (name=="rangeAt" && args.first()<Some(position)));
    let mut ranges=p.rows[start..].iter().take_while(|(name,args)|
        name=="rangeAt" && args.first()==Some(position));
    let Some((_,args))=ranges.next() else{return false};
    matches!(args.as_slice(),[_,owner,lo,hi] if owner==file && span.is_none_or(|s|s==(lo,hi)))
        && ranges.next().is_none()
}

struct Replay{
    digest:String,
    language:Language,
    records:Arc<BTreeSet<Witness>>,
}

/// The authorization callback must check a live host grant without acquiring
/// the catalog lock. A verifier belongs to a single approved file inventory.
/// The bounded memo only holds parser observations, never an authorization.
pub struct SyntaxVerifier{
    tool:Arc<Tool>,
    allowed:BTreeMap<String,Language>,
    documents:BTreeSet<String>,
    authorized:Box<dyn Fn()->bool+Send+Sync>,
    cache:Mutex<Vec<Replay>>,
}
impl SyntaxVerifier{
    pub fn new(tool:Arc<Tool>,files:Vec<File>,authorized:impl Fn()->bool+Send+Sync+'static)->Self{
        let allowed=files.iter().filter_map(|f|Some((file_id(f).ok()?,language(f)?))).collect();
        let documents=files.iter().filter(|f|document(f)).filter_map(|f|file_id(f).ok()).collect();
        Self{tool,allowed,documents,authorized:Box::new(authorized),cache:Mutex::new(Vec::new())}
    }
    fn verify(&self,p:&Package,s:&package::Source,excerpt:&[u8])->Option<bool>{
        let ((table,args),object,lo,hi,producer)=s;
        if !(self.authorized)(){return None}
        if *producer==identity_key(&["inventory","1"]){
            return Some(super::inventory::verify(p,s,excerpt,|tag|self.allowed.contains_key(tag)||self.documents.contains(tag)))
        }
        if *producer!=identity_key(&[NAME,self.tool.digest()]){return None}
        let ObjectId::Number(id)=object else{return None};
        let mut objects=p.objects.iter().filter(|(k,_)|k==object);
        let (_,bytes)=objects.next()?;
        if objects.next().is_some() || bytes.len()>64*1024*1024{return None}
        let a=usize::try_from(&lo.0).ok()?;
        let b=usize::try_from(&hi.0).ok()?;
        if bytes.get(a..b)?!=excerpt{return None}
        let [path,blob,site]:[String;3]=dictionary(p,args.first()?,"occurrence")?.try_into().ok()?;
        let lang=*self.allowed.get(&path)?;
        let digest=format!("{:x}",Sha256::digest(bytes));
        if dictionary(p,id,"blob")?.as_slice()!=std::slice::from_ref(&digest) || blob!=identity_key(&[&digest]){return None}
        let owner=bound_file(p,&path,&blob,id)?;
        let anchor=|pos|anchored(p,pos,&owner,Some((lo,hi)));
        let role=match (table.as_str(),args.as_slice()){
            ("rangeAt",[pos,file,start,end]) if start==lo && end==hi && file==&owner && anchor(pos)=>Role::Range,
            ("tokenRole",[pos,k]) if *k==Nat::from(3) && anchor(pos)=>Role::Call,
            ("calleeName",[pos,r]) if anchored(p,pos,&owner,None) && anchor(r)=>{
                let [other,obj,reference]:[String;3]=dictionary(p,r,"occurrence")?.try_into().ok()?;
                if other!=path || obj!=blob{return None}
                Role::Callee(reference)
            }
            _=>return None,
        };
        let expected=Witness{site,role,lo:lo.clone(),hi:hi.clone()};
        Some(self.observations(lang,bytes,digest)?.contains(&expected))
    }
    fn observations(&self,lang:Language,bytes:&[u8],digest:String)->Option<Arc<BTreeSet<Witness>>>{
        let mut cache=self.cache.lock().ok()?;
        if !(self.authorized)(){return None}
        if let Some(hit)=cache.iter().find(|r|r.digest==digest && r.language==lang){
            return Some(hit.records.clone())
        }
        let mut keys=Keys::default();
        let report=self.tool.replay(lang,bytes,1.into(),|k|keys.intern(k),&*self.authorized).ok()?;
        let records=Arc::new(witnesses(report,&keys)?);
        if cache.len()>=8 || cache.iter().map(|entry|entry.records.len()).sum::<usize>()+records.len()>100_000{
            cache.clear();
        }
        cache.push(Replay{digest,language:lang,records:records.clone()});
        Some(records)
    }
}
impl EvidenceVerifier for SyntaxVerifier{
    fn source(&self,p:&Package,s:&package::Source,excerpt:&[u8])->bool{
        self.verify(p,s,excerpt)==Some(true) && (self.authorized)()
    }
    fn approval(&self,_:&Package,_:&package::Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{
        git::repository::{Registry,tests::Fixture},
        workspace::{sync::{Mode,Plan,Published},sync_build::Builder},
    };
    use std::{env,fs,path::PathBuf,sync::atomic::{AtomicBool,Ordering}};
    use triai_core::{package::History,workspace::{Inputs,Mount,Selection}};

    #[test]
    fn syntax_only_history_and_slot_qualified_inventory_are_distinct(){
        use publish::Value::{Id,Scalar};
        let file=File{slot:None,path:b"src/\xff.ets".to_vec()};
        let other=File{slot:Some("api".into()),..file.clone()};
        let path=file_id(&file).unwrap();
        let foreign=file_id(&other).unwrap();
        let blob=("blob".to_owned(),identity_key(&[format!("{:x}",Sha256::digest(b"x"))]));
        let key=file_key(&path,&blob.1);
        let anchor=("occurrence".into(),identity_key(&[path.as_str(),blob.1.as_str(),"occ"]));
        let policy=Policy{versions:[
            (NAME.into(),("grammar".into(),Owner::Language)),
            ("inventory".into(),("1".into(),Owner::Build)),
        ].into()};
        let mut captures=vec![publish::Capture{
            object:blob.clone(),bytes:b"x".to_vec(),producer:NAME.into(),version:"grammar".into(),
            facts:vec![Fact{name:"rangeAt".into(),values:vec![
                Id(anchor),Id(key.clone()),Scalar(0.into()),Scalar(1.into())],span:0..1}],
        }];
        let prepare=|captures:&[publish::Capture]|publish::prepare(&History::default(),"a",&policy,captures).unwrap();
        let object=|p:&Package|p.dictionary.iter().find(|(_,kind,_)|kind=="blob").unwrap().0.clone();
        let old=prepare(&captures);
        let owner=bound_file(&old,&path,&blob.1,&object(&old)).unwrap();
        assert!(anchored(&old,&old.rows[0].1[0],&owner,Some((&0.into(),&1.into()))));
        let binding=|tag:&str|Fact{name:"fileIn".into(),values:vec![
            Id(("tree".into(),identity_key(&["commit"]))),Id(key.clone()),
            Id(("path".into(),identity_key(&[tag]))),Id(blob.clone())],span:0..1};
        captures.push(publish::Capture{object:("manifest".into(),identity_key(&["workspace"])),
            bytes:b"m".to_vec(),producer:"inventory".into(),version:"1".into(),facts:vec![binding(&path)]});
        let current=prepare(&captures);
        assert!(bound_file(&current,&path,&blob.1,&object(&current)).is_some());
        assert!(bound_file(&current,&foreign,&blob.1,&object(&current)).is_none());
        assert!(bound_file(&current,&path,&blob.1,&0.into()).is_none());
        captures[1].facts.push(binding(&foreign));
        let ambiguous=prepare(&captures);
        assert!(bound_file(&ambiguous,&path,&blob.1,&object(&ambiguous)).is_none());
        captures[1].facts.remove(0);
        let swapped=prepare(&captures);
        assert!(bound_file(&swapped,&path,&blob.1,&object(&swapped)).is_none());
        captures[1].facts.clear();
        let missing=prepare(&captures);
        assert!(bound_file(&missing,&path,&blob.1,&object(&missing)).is_none());
    }

    #[test]
    fn reject_inferred_facts_and_control_unresolved_occurrences(){
        let mut keys=Keys::default();
        let pos=keys.intern(Key::Occurrence("site".into()));
        let report=|name:&str,args:Vec<Nat>|Report{
            facts:vec![((name.into(),args),0..3)],..Report::default()
        };
        assert!(witnesses(report("tokenRole",vec![pos.clone(),3.into()]),&keys).is_some());
        assert!(witnesses(report("calleeName",vec![pos.clone(),700.into()]),&keys).is_none());
        assert!(witnesses(report("completeScope",vec![pos.clone(),1.into()]),&keys).is_none());
        assert!(witnesses(report("rangeAt",vec![pos,1.into(),0.into(),4.into()]),&keys).is_none());
    }

    #[test]
    #[ignore="requires the trusted pinned native grammar bundle"]
    fn pinned_dual_language_incremental_and_replay(){
        let root=PathBuf::from(env::var_os("TRIAI_GRAMMAR_DIR").unwrap());
        let pin=env::var("TRIAI_GRAMMAR_SHA256").unwrap();
        let tool=Arc::new(Tool::bundle(&root,&pin).unwrap());
        let repo=Fixture::new();
        let files=["sample.cj","sample.ets"].map(|path|File{slot:None,path:path.as_bytes().to_vec()}).to_vec();
        fs::write(repo.0.join("sample.cj"),include_bytes!("../../../../fixtures/languages/cangjie/before.cj")).unwrap();
        fs::write(repo.0.join("sample.ets"),include_bytes!("../../../../fixtures/languages/arkts/before.ets")).unwrap();
        repo.git(&["add","sample.cj","sample.ets"]);
        repo.git(&["commit","-qm","original"]);
        let mut registry=Registry::default();
        registry.grant("app",&repo.0).unwrap();
        let snapshot=||Inputs{
            workspace:"w".into(),root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
            dependencies:BTreeMap::new(),configuration:b"dev".to_vec(),producer:NAME.into(),coverage:b"syntax".to_vec(),
        }.resolve(|m|registry.resolve(m).ok()).unwrap();
        let create=||Builder::new(Languages::new(tool.clone(),files.clone()));
        let mut builder=create();
        let granted=Arc::new(AtomicBool::new(true));
        let flag=granted.clone();
        let verifier=SyntaxVerifier::new(tool.clone(),files.clone(),move||flag.load(Ordering::Acquire));
        let mut history=History::default();
        let mut plan=Plan{id:"main".into(),generation:1,snapshot:snapshot(),previous:None,mode:Mode::Initial};
        for (release,update) in [
            ("base",None),
            ("cj",Some(("sample.cj",include_bytes!("../../../../fixtures/languages/cangjie/after.cj").as_slice()))),
            ("ets",Some(("sample.ets",include_bytes!("../../../../fixtures/languages/arkts/after.ets").as_slice()))),
        ]{
            if let Some((path,bytes))=update{
                fs::write(repo.0.join(path),bytes).unwrap();
                repo.git(&["commit","-qam",release]);
                plan.generation+=1;
                plan.mode=Mode::FastForward;
                plan.snapshot=snapshot();
            }
            let package=builder.build(&plan,&registry,&history,release,&||false).unwrap();
            assert_eq!(package,create().build(&plan,&registry,&history,release,&||false).unwrap());
            for (table,count) in [("rangeAt",8),("calleeName",2),("tokenRole",2),
                ("validTarget",1),("targetUnit",2),("memberOf",2),("buildPath",2),
                ("fileIn",2),("byteSize",2),("completeScope",0)]{
                assert_eq!(package.rows.iter().filter(|(t,_)|t==table).count(),count);
            }
            history.accept_verified(&serde_json::to_vec(&package).unwrap(),&verifier).unwrap();
            granted.store(false,Ordering::Release);
            assert!(package.verify_evidence(&verifier).is_err());
            granted.store(true,Ordering::Release);
            let partial=SyntaxVerifier::new(tool.clone(),vec![files[0].clone()],||true);
            assert!(package.verify_evidence(&partial).is_err());
            let mut detached=package.clone();
            detached.rows.retain(|row|row.0!="fileIn");
            detached.sources.retain(|s|s.0.0!="fileIn");
            assert!(detached.verify_evidence(&verifier).is_err());
            let mut altered=package.clone();
            altered.objects[0].1[0]^=1;
            assert!(altered.verify_evidence(&verifier).is_err());
            let mut shifted=package.clone();
            let site=shifted.sources.iter_mut().find(|((name,_),_,_,_,_)|name=="calleeName").unwrap();
            site.2=0.into();
            assert!(shifted.verify_evidence(&verifier).is_err());
            plan.previous=Some(Published{commit:plan.snapshot.root().commit.clone(),
                fingerprint:plan.snapshot.fingerprint(),release:release.into(),published_at:plan.generation});
        }
    }
}
