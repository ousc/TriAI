//! Build a detached package from pinned Git objects. Cache only symbolic facts;
//! the publication dictionary and all archived bytes are prepared anew. A
//! candidate cannot advance History or grant authorization to read a repository.
use super::{
    capture::{self,Capture,File},
    sync::{Failure,Mode,Plan},
};
use crate::{
    contract::Owner,
    git::repository::{self,Registry},
    publish::{self,Fact,Key,Policy,Value},
};
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::{
    incremental::impact::{self,Input,Manifest},
    package::{self,History,Package,identity_key},
};
pub(super) mod assembly;
mod tracking;
pub use tracking::Delta;

/// Use Snapshot unless the producer can enumerate *all* of its dependencies.
/// Bytes is only for facts intrinsic to one blob, independent of all context.
pub enum Scope{
    Snapshot,
    Bytes,
    Declared(capture::Producer),
}
pub struct Unit{
    pub id:String,
    pub producer:String,
    pub source:File,
    pub scope:Scope,
}
#[derive(Clone)]
pub struct Source<'a>{
    pub unit:&'a Unit,
    pub capture:&'a Capture,
    pub blob:Key,
    pub bytes:&'a [u8],
}

/// The trusted host supplies this adapter and the approved versions. Never
/// accept a producer or an ownership policy from a management request.
pub trait Producer{
    fn policy(&self)->Policy;
    /// Opt in only for producers whose units are an explicit file allowlist.
    /// Paths and mounted slots are taken from the capture, never inferred.
    fn inventory(&self)->bool{false}
    /// Return the complete set of requested outputs, including unchanged ones.
    fn units(&self,capture:&Capture)->Result<Vec<Unit>,Failure>;
    fn facts(&mut self,source:Source<'_>,cancelled:&dyn Fn()->bool)->Result<Vec<Fact>,Failure>;
    /// Extra pinned tools, options and selected dependency content, when
    /// these are not already covered by the adapter version and unit scope.
    fn analysis_inputs(&self,_:&Source<'_>)->Result<Option<crate::refresh::Inputs>,Failure>{
        Ok(None)
    }
    /// The host must return every consulted range, including misses. The
    /// built-in syntax adapter also works when wrapped by a path allowlist.
    fn footprint(&self,source:&Source<'_>,facts:&[Fact])->Result<crate::refresh::Footprint,Failure>{
        if source.unit.producer=="triai-syntax" {return tracking::syntax(source,facts)}
        Ok(crate::refresh::Footprint::default())
    }
}

/// A deliberately narrow built-in producer for approved regular files.
/// This does not infer language semantics or certify scope completeness.
pub struct FileSizes(std::sync::Arc<[File]>);
impl FileSizes{
    pub fn new(files:Vec<File>)->Self{Self(files.into())}
}
const SIZES:&str="triai.git.byte-size";

/// Verifies byte lengths and the pinned inventory. Repository access still
/// comes from the trusted capture path and its explicit list of units.
#[derive(Clone,Copy,Default)]
pub struct FileSizeVerifier;
impl package::EvidenceVerifier for FileSizeVerifier{
    fn source(&self,p:&Package,s:&package::Source,excerpt:&[u8])->bool{
        if s.4==identity_key(&["inventory","1"]){
            return s.0.0!="byteSize" && super::inventory::verify(p,s,excerpt,|_|true)
        }
        let ((name,args),object,start,end,producer)=s;
        let [blob,len]=args.as_slice() else{return false};
        if name!="byteSize" || !matches!(object,package::ObjectId::Number(id) if id==blob) ||
            *start!=package::Nat::from(0) || end!=len || *len!=package::Nat::from(excerpt.len() as u64) ||
            producer!=&identity_key(&[SIZES,"1"]){return false}
        let key=identity_key(&[format!("{:x}",Sha256::digest(excerpt))]);
        p.dictionary.iter().any(|(id,kind,value)|id==blob && kind=="blob" && value==&key)
    }
    fn approval(&self,_:&Package,_:&package::Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
}
impl Producer for FileSizes{
    fn inventory(&self)->bool{true}
    fn policy(&self)->Policy{Policy{versions:[(SIZES.into(),("1".into(),Owner::Build))].into()}}
    fn units(&self,_:&Capture)->Result<Vec<Unit>,Failure>{
        self.0.iter().map(|file|Ok(Unit{
            id:file_id(file)?,producer:SIZES.into(),source:file.clone(),scope:Scope::Bytes,
        })).collect()
    }
    fn facts(&mut self,source:Source<'_>,_:&dyn Fn()->bool)->Result<Vec<Fact>,Failure>{
        let len=source.bytes.len();
        Ok(vec![Fact{
            name:"byteSize".into(),
            values:vec![Value::Id(source.blob),Value::Scalar((len as u64).into())],
            span:0..len,
        }])
    }
}

pub(super) fn file_id(file:&File)->Result<String,Failure>{
    serde_json::to_string(&(&file.slot,&file.path)).map_err(|_|Failure::Invalid)
}
fn check(cancelled:&dyn Fn()->bool)->Result<(),Failure>{
    if cancelled(){Err(Failure::Cancelled)}else{Ok(())}
}
fn load(plan:&Plan,registry:&Registry,sources:capture::Sources<'_>)->Result<Capture,Failure>{
    let snapshot=&plan.snapshot;
    if !snapshot.root().changes.is_empty() || snapshot.inputs().dependencies.keys().any(|k|
        snapshot.dependency(k).is_none_or(|rev|!rev.changes.is_empty())
    ){return Err(Failure::Invalid)}
    // Replay only revisions observed by this job, even if refs have moved.
    let inputs=snapshot.inputs();
    let mut pins=BTreeMap::from([(inputs.root.clone(),snapshot.root().clone())]);
    for (slot,mount) in &inputs.dependencies{
        pins.insert(mount.clone(),snapshot.dependency(slot).ok_or(Failure::Missing)?.clone());
    }
    let pinned=inputs.clone().resolve(|mount|pins.remove(mount)).map_err(|_|Failure::Invalid)?;
    Capture::read_selected(registry,pinned,sources).map_err(|e|match e{
        capture::Error::Repository(repository::Error::Unauthorized|repository::Error::UnsafePath)=>Failure::Unauthorized,
        capture::Error::Repository(repository::Error::Missing)=>Failure::Missing,
        _=>Failure::Build,
    })
}

type Manifests=BTreeMap<String,Option<Manifest>>;
struct Baseline{
    release:String,
    fingerprint:String,
    manifests:Manifests,
    facts:BTreeMap<String,Vec<Fact>>,
    traces:tracking::Traces,
    sources:Vec<package::Source>,
}
type Branch=(String,String,String);
use crate::production::source_inventory::{clauses,joint::JointPlan};
pub struct Builder{
    joint:Option<(String,JointPlan)>,
    pub(super) clause_inputs:bool,
    pub(super) agent:Box<dyn clauses::Agent+Send>,
    pub(super) replies:BTreeMap<[u8;32],clauses::Receipt>,
    producer:Box<dyn Producer+Send>,
    explicit:Option<std::sync::Arc<[File]>>,
    syntax:Option<super::sync_language::Registration>,
    cache:BTreeMap<Branch,Baseline>,
    latest:BTreeMap<Branch,triai_core::workspace::Target>,
}
impl Builder{
    pub fn new(producer:impl Producer+Send+'static)->Self{
        // Only the installed Languages implementation can reuse syntax rows
        // directly. A producer name or a workspace setting confers no trust.
        let syntax=(&producer as &dyn std::any::Any).downcast_ref::<super::sync_language::Languages>()
            .map(super::sync_language::Languages::registration);
        // FileSizes and structural Languages have exhaustive allowlists.
        // Other producers may discover units by inspecting any tracked file.
        let explicit=(&producer as &dyn std::any::Any).downcast_ref::<FileSizes>()
            .map(|sizes|sizes.0.clone())
            .or_else(||syntax.as_ref().and_then(|s|s.structural_inputs()));
        Self{joint:None,explicit,clause_inputs:false,agent:Box::new(clauses::Local),replies:BTreeMap::new(),producer:Box::new(producer),syntax,cache:BTreeMap::new(),latest:BTreeMap::new()}
    }
    pub fn restrict_capture(&mut self, files:&[File]) {
        self.clause_inputs=false;
        self.explicit=Some(files.to_vec().into());
    }
    pub fn syntax_verifier(&self,authorized:impl Fn()->bool+Send+Sync+'static)
        ->Option<super::sync_language::SyntaxVerifier>{
        self.syntax.as_ref().map(|r|r.verifier(authorized))
    }
    pub(super) fn syntax_matches(&self,verifier:&super::sync_language::SyntaxVerifier)->bool{
        self.syntax.as_ref().is_some_and(|r|r.matches(verifier))
    }
    /// Only a trusted host may install a provider. Repository data cannot select it.
    pub fn with_clause_agent(mut self,agent:impl clauses::Agent+Send+'static)->Self{
        self.agent=Box::new(agent);
        self.replies.clear();
        self
    }
    /// Replace the host-approved view before the next capture. An obsolete
    /// snapshot cannot silently shed proposals or keep a stale verified edge.
    pub fn set_joint_plan(&mut self,catalog:String,plan:JointPlan){
        self.joint=Some((catalog,plan));
    }
    pub fn clear(&mut self){self.cache.clear();self.replies.clear();self.joint=None;}
    /// Use the branch's durable history. Discarded candidates never qualify
    /// for reuse unless their release and fingerprint were actually promoted.
    pub fn build(&mut self,plan:&Plan,registry:&Registry,history:&History,release:&str,
        cancelled:&dyn Fn()->bool)->Result<Package,Failure>{
        self.build_with(plan,registry,history,release,cancelled,|_,_,_,_|Ok(())).map(|(package,_)|package)
    }
    pub fn build_tracked(&mut self,plan:&Plan,registry:&Registry,history:&History,release:&str,
        cancelled:&dyn Fn()->bool)->Result<(Package,Delta),Failure>{
        self.build_with(plan,registry,history,release,cancelled,tracking::delta)
    }
    fn build_with<T>(&mut self,plan:&Plan,registry:&Registry,history:&History,release:&str,
        cancelled:&dyn Fn()->bool,
        summarize:impl FnOnce(Option<&Baseline>,&Package,&tracking::Traces,BTreeSet<String>)->Result<T,Failure>,
    )->Result<(Package,T),Failure>{
        check(cancelled)?;
        if history.head()!=plan.previous.as_ref().map(|p|p.release.as_str()){return Err(Failure::Cancelled)}
        if release.trim()!=release || release.is_empty() || release.len()>255 || release.chars().any(char::is_control){
            return Err(Failure::Invalid)
        }
        let inputs=plan.snapshot.inputs();
        let key=(inputs.workspace.clone(),inputs.root.repository.clone(),plan.id.clone());
        let fingerprint=plan.snapshot.fingerprint();
        let target=triai_core::workspace::Target{generation:plan.generation,fingerprint:fingerprint.clone()};
        if plan.generation==0 || self.latest.get(&key).is_some_and(|last|
            last.generation>plan.generation || (last.generation==plan.generation && last!=&target)
        ){return Err(Failure::Cancelled)}
        // A failed newer scan must not allow an older completion to replace
        // the branch baseline. Retries of the exact same target remain valid.
        self.latest.insert(key.clone(),target.clone());
        let syntax_only=self.syntax.as_ref().is_some_and(|s|s.default_profile(inputs));
        let mut paths=BTreeMap::<_,BTreeSet<&[u8]>>::new();
        let sources=if self.clause_inputs {capture::Sources::Clauses}
            else if syntax_only && self.explicit.is_none() {capture::Sources::Syntax}
            else if let Some(files)=&self.explicit {
                // A mount can occur under multiple slots. Load their union
                // once, preserving the original slot on every publication unit.
                for file in files.iter() {
                    let mount=match &file.slot {
                        None=>Some(&inputs.root),
                        Some(slot)=>inputs.dependencies.get(slot),
                    };
                    // Unknown slots still fail at capture.source below, after
                    // every declared mount has passed its authorization check.
                    if let Some(mount)=mount {
                        paths.entry(mount).or_default().insert(file.path.as_slice());
                    }
                }
                capture::Sources::Explicit(&paths)
            }
            else {capture::Sources::All};
        let capture=load(plan,registry,sources)?;
        if let (Some(_),Some(files))=(&self.syntax,&self.explicit){
            capture.check_structure_budget(files)?;
        }
        check(cancelled)?;
        let baseline=self.cache.get(&key).filter(|b|{
            // Capture and manifests are reconstructed for the entire target.
            // Ancestry is irrelevant once the promoted baseline and its
            // fingerprint match. impact::affected compares both input sets.
            !matches!(plan.mode,Mode::Initial) &&
            plan.previous.as_ref().is_some_and(|p|p.release==b.release && p.fingerprint==b.fingerprint)
        });
        let mut policy=self.producer.policy();
        let units=self.producer.units(&capture)?;
        let context=tracking::context(&capture)?;
        let mut manifests=Manifests::new();
        let mut captured=Vec::new();
        for unit in &units{
            check(cancelled)?;
            if unit.id.trim().is_empty() || manifests.contains_key(&unit.id){return Err(Failure::Invalid)}
            let (version,owner)=policy.versions.get(&unit.producer).ok_or(Failure::Unauthorized)?;
            if !matches!(owner,Owner::Build|Owner::Language){return Err(Failure::Unauthorized)}
            let bytes=capture.source(unit.source.slot.as_deref(),&unit.source.path).ok_or(Failure::Missing)?;
            let digest=format!("{:x}",Sha256::digest(bytes));
            let mut manifest=match &unit.scope{
                Scope::Snapshot=>Manifest::from([((Input::Build,"snapshot".into()),fingerprint.clone())]),
                Scope::Bytes=>Manifest::new(),
                Scope::Declared(scope)=>{
                    let mut m=capture.manifests(std::slice::from_ref(scope)).map_err(|_|Failure::Build)?;
                    m.remove(&scope.name).flatten().ok_or(Failure::Build)?
                }
            };
            manifest.insert((Input::Applicability,"source".into()),file_id(&unit.source)?);
            manifest.insert((Input::Applicability,"blob".into()),digest.clone());
            manifest.insert((Input::Applicability,"adapter".into()),identity_key(&[&unit.producer,version]));
            manifest.insert((Input::Applicability,"context".into()),context.clone());
            let blob=("blob".into(),identity_key(&[digest]));
            tracking::fingerprint(self.producer.as_ref(),&Source{
                unit,capture:&capture,blob:blob.clone(),bytes,
            },version,&mut manifest)?;
            manifests.insert(unit.id.clone(),Some(manifest));
            captured.push(publish::Capture{
                object:blob,bytes:bytes.to_vec(),
                producer:unit.producer.clone(),version:version.clone(),facts:Vec::new(),
            });
        }
        let empty=Manifests::new();
        let dirty=impact::affected(baseline.map_or(&empty,|b|&b.manifests),&manifests);
        let (traces,recomputed)=tracking::refresh(self.producer.as_mut(),&capture,&units,
            &mut captured,baseline,dirty,cancelled)?;
        check(cancelled)?;
        if policy.versions!=self.producer.policy().versions{return Err(Failure::Cancelled)}
        // Recreate publication-specific rows even when every file is clean.
        // Only the original per-unit symbolic analysis belongs in the cache.
        if self.producer.inventory(){
            let publication=assembly::publication(plan,release,&fingerprint);
            assembly::append(&capture,&publication,&units,&mut captured,&mut policy,cancelled)?;
        }
        let mut package=publish::prepare(history,release,&policy,&captured).map_err(|_|Failure::Build)?;
        let proposals=self.joint.as_ref().map(|(trusted,v)|v.checked(trusted,&plan.snapshot))
            .transpose().map_err(|_|Failure::Build)?;
        let replies=crate::production::source_inventory::produce_joint(&mut package,self.agent.as_mut(),&self.replies,proposals).map_err(|_|Failure::Build)?;
        check(cancelled)?;
        let delta=summarize(baseline,&package,&traces,recomputed)?;
        captured.truncate(units.len());
        let facts=units.into_iter().zip(captured).map(|(unit,out)|(unit.id,out.facts)).collect();
        let sources=package.sources.clone();
        check(cancelled)?;
        if self.latest.get(&key)!=Some(&target){return Err(Failure::Cancelled)}
        self.replies=replies;
        self.cache.insert(key,Baseline{release:release.into(),fingerprint,manifests,facts,traces,sources});
        Ok((package,delta))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{git::repository::tests::Fixture,workspace::sync::Published};
    use std::{fs,sync::{Arc,atomic::{AtomicUsize,Ordering}}};
    use triai_core::workspace::{Inputs,Mount,Selection};

    fn file(name:&str)->File{File{slot:None,path:name.as_bytes().to_vec()}}
    fn plan(registry:&Registry)->Plan{
        let inputs=Inputs{
            workspace:"w".into(),root:Mount{repository:"app".into(),selection:Selection::Branch("main".into())},
            dependencies:BTreeMap::new(),configuration:b"debug".to_vec(),coverage:b"src".to_vec(),producer:"git".into(),
        };
        Plan{id:"tracking".into(),generation:1,snapshot:inputs.resolve(|m|registry.resolve(m).ok()).unwrap(),
            previous:None,mode:Mode::Initial}
    }
    fn repo()->(Fixture,Registry){
        let root=Fixture::new();
        fs::write(root.0.join("two"),[0,255]).unwrap();
        root.git(&["add","two"]);
        root.git(&["commit","-q","-m","base"]);
        let mut registry=Registry::default();
        registry.grant("app",&root.0).unwrap();
        (root,registry)
    }

    #[test]
    fn explicit_capture_skips_unlisted_blobs_but_authenticates_selected_bytes(){
        let (root,registry)=repo();
        let task=plan(&registry);
        let loose=|name:&str|{
            let id=root.git(&["rev-parse",&format!("HEAD:{name}")]);
            root.0.join(".git/objects").join(&id[..2]).join(&id[2..])
        };
        let other=loose("two");
        let selected=loose("one");
        let replacement=fs::read(&other).unwrap();
        fs::remove_file(other).unwrap();
        let mut builder=Builder::new(FileSizes::new(vec![file("one")]));
        let history=History::default();
        let package=builder.build(&task,&registry,&history,"only",&||false).unwrap();
        package.verify_evidence(&FileSizeVerifier).unwrap();
        // A generic producer and the overlay reader retain complete capture.
        assert!(load(&task,&registry,capture::Sources::All).is_err());
        assert!(registry.working_tree(&task.snapshot.inputs().root).is_err());
        fs::remove_file(&selected).unwrap();
        fs::write(selected,replacement).unwrap();
        assert_eq!(builder.build(&task,&registry,&history,"only",&||false),Err(Failure::Build));
    }

    #[test]
    fn explicit_capture_checks_authorization_even_without_selected_paths(){
        let (_root,mut registry)=repo();
        let dep=Fixture::new();
        dep.git(&["commit","-q","-m","dep"]);
        registry.grant("dep",&dep.0).unwrap();
        let mut task=plan(&registry);
        let mut inputs=task.snapshot.inputs().clone();
        inputs.dependencies.insert("unused".into(),Mount{
            repository:"dep".into(),selection:Selection::Branch("main".into()),
        });
        task.snapshot=inputs.resolve(|m|registry.resolve(m).ok()).unwrap();
        registry.revoke("dep");
        let mut builder=Builder::new(FileSizes::new(vec![file("one")]));
        assert_eq!(builder.build(&task,&registry,&History::default(),"a",&||false),Err(Failure::Unauthorized));
    }

    #[test]
    fn independent_source_inventory_roundtrip(){
        use crate::production::source_inventory::{read,residuals};
        let (root,registry)=repo();
        let input=std::env::var_os("TRIAI_INVENTORY_FIXTURE").map(|p|fs::read(p).unwrap())
            .unwrap_or_else(||b"# Rules\nA value must be declared.\n".to_vec());
        fs::write(root.0.join("Rules.md"),input).unwrap();
        root.git(&["add","Rules.md"]);
        root.git(&["commit","-q","-m","rules"]);
        let mut history=History::default();
        let p=Builder::new(FileSizes::new(vec![file("Rules.md")])).build(
            &plan(&registry),&registry,&history,"rules",&||false).unwrap();
        let mut published=history.accept_verified(&serde_json::to_vec(&p).unwrap(),&FileSizeVerifier).unwrap();
        let sites=read(&published).unwrap();
        let first=sites.iter().find(|s|s.kind=="obligation").unwrap();
        assert_eq!(first.path,"Rules.md");
        let residual=residuals(&sites,&[first.clone()].into());
        assert_eq!(residual.clusters.values().map(Vec::len).sum::<usize>(),sites.len()-1);
        println!("sites={} first={} line={}",sites.len(),first.kind,first.line);
        let obj=published.objects.iter_mut().find(|(id,_)|matches!(id,package::ObjectId::Name(n) if n.starts_with("source-inventory/"))).unwrap();
        obj.1.push(0);
        assert!(read(&published).is_err());
    }
    #[test]
    fn scoped_inventory_replays_complete_answers(){
        use crate::production::{source_inventory::{Scope,read},read_trace::{FrozenTrace,Outcome}};
        let (root,registry)=repo();
        let mut files=vec![];
        if let Some(path)=std::env::var_os("TRIAI_INVENTORY_ROOT"){
            for entry in fs::read_dir(path).unwrap(){
                let path=entry.unwrap().path();
                if path.extension().is_none_or(|ext|ext!="md"){continue}
                let name=path.file_name().unwrap().to_str().unwrap();
                fs::copy(&path,root.0.join(name)).unwrap();
                files.push(file(name));
            }
        }else{
            for (name,body) in [("doc.md","# Scope\nUse **Scope** and **Other**.\n"),("other.md","# Other\n# Other\nUse **Absent**.\n")]{
                fs::write(root.0.join(name),body).unwrap();
                files.push(file(name));
            }
        }
        files.sort_by(|a,b|a.path.cmp(&b.path));
        root.git(&["add","."]);
        root.git(&["commit","-q","-m","docs"]);
        let mut history=History::default();
        let p=Builder::new(FileSizes::new(vec![file("two")])).build_with_documents(
            &plan(&registry),&registry,&history,"docs",&files,None,&||false).unwrap().package;
        let published=history.accept_verified(&serde_json::to_vec(&p).unwrap(),&FileSizeVerifier).unwrap();
        let sites=read(&published).unwrap();
        let findings=crate::production::source_inventory::approved_findings(&published).unwrap();
        let mut statuses=std::collections::BTreeMap::new();
        for r in &findings{*statuses.entry((&r.kind,&r.status)).or_insert(0usize)+=1;}
        println!("findings {statuses:?}");
        let scope=Scope::new(&sites);
        let mut counts=std::collections::BTreeMap::new();
        let mut reads=vec![];
        for s in &sites {
            let group=counts.entry(&s.kind).or_insert([0usize;5]);
            group[0]+=1;
            if let Some((_,r))=scope.lookup(s){
                group[match r.outcome{Outcome::Unique=>1,Outcome::Ambiguous=>2,Outcome::Empty=>3,Outcome::Collection=>4,_=>unreachable!()}]+=1;
                reads.push(r);
            }
        }
        println!("scope [total,unique,ambiguous,empty,identical] {counts:?}");
        let trace=FrozenTrace::freeze(reads).unwrap();
        let restored=FrozenTrace::restore(trace.digest(),&trace.encode().unwrap()).unwrap();
        restored.revalidate(|q|scope.replay(q)).unwrap();
        let mut different=sites.clone();
        different.retain(|s|s.kind!="term"&&s.kind!="reference");
        let changed=Scope::new(&different);
        assert!(restored.revalidate(|q|changed.replay(q)).is_err());
    }
    #[test]
    fn authorized_clause_agent_is_frozen_before_detached_replay(){
        use crate::production::source_inventory::{approved_findings,read};
        struct Probe(Arc<AtomicUsize>);
        impl clauses::Agent for Probe{
            fn identity(&self)->[u8;32]{[71;32]}
            fn decide(&mut self,t:&clauses::Task<'_>)->clauses::Decision{
                self.0.fetch_add(1,Ordering::Relaxed);
                assert_eq!(t.choices[0].path,"terms.md");
                assert_eq!(t.definitions[0][0].name,"`entry` means the first element.");
                clauses::Decision::Select(0)
            }
        }
        let (root,registry)=repo();
        fs::write(root.0.join("terms.md"),"`entry` means the first element.").unwrap();
        fs::write(root.0.join("use.md"),"If `entry` is absent, the lookup must fail.").unwrap();
        root.git(&["add","."]);
        root.git(&["commit","-q","-m","conditions"]);
        let calls=Arc::new(AtomicUsize::new(0));
        let mut b=Builder::new(FileSizes::new(vec![file("two")])).with_clause_agent(Probe(calls.clone()));
        let files=[file("terms.md"),file("use.md")];
        let run=|b:&mut Builder|b.build_with_documents(&plan(&registry),&registry,&History::default(),"docs",&files,None,&||false).unwrap().package;
        let p=run(&mut b);
        assert_eq!(calls.load(Ordering::Relaxed),1);
        assert_eq!(run(&mut b),p);
        read(&p).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed),1);
        let rows=approved_findings(&p).unwrap();
        let r=rows.iter().find(|r|r.kind=="condition").unwrap();
        assert_eq!(r.status,"candidate");
        assert_ne!(r.to.as_ref(),Some(&r.from));
        assert_eq!(r.target_line,Some(1));
    }

    #[test]
    #[ignore="requires local authorized Markdown corpus and host response paths"]
    fn offline_clause_review(){
        use crate::production::source_inventory::{approved_findings,read};
        use std::env;
        let (root,registry)=repo();
        let mut files=vec![];
        for entry in fs::read_dir(env::var_os("TRIAI_INVENTORY_ROOT").unwrap()).unwrap(){
            let path=entry.unwrap().path();
            if path.extension().is_none_or(|e|e!="md"){continue}
            let name=path.file_name().unwrap().to_str().unwrap();
            fs::copy(&path,root.0.join(name)).unwrap();
            files.push(file(name));
        }
        files.sort_by(|a,b|a.path.cmp(&b.path));
        root.git(&["add","."]);
        root.git(&["commit","-q","-m","scope"]);
        let mut b=Builder::new(FileSizes::new(files));
        if let Some(response)=env::var_os("TRIAI_AGENT_RESPONSE"){
            let (provider,answers):(String,BTreeMap<String,Option<usize>>)=serde_json::from_slice(&fs::read(response).unwrap()).unwrap();
            assert!(!answers.is_empty());
            b=b.with_clause_agent(clauses::Reviewed::new(sha2::Sha256::digest(provider.as_bytes()).into(),answers));
        }
        let mut history=History::default();
        let p=b.build(&plan(&registry),&registry,&history,"review",&||false).unwrap();
        let release=history.accept_verified(&serde_json::to_vec(&p).unwrap(),&FileSizeVerifier).unwrap();
        let sites=read(&release).unwrap();
        let discovery=clauses::Discovery::new(&sites);
        let batch=discovery.pending().collect::<Result<Vec<_>,_>>().unwrap();
        if let Some(out)=env::var_os("TRIAI_AGENT_REQUESTS"){
            fs::write(out,serde_json::to_vec(&batch).unwrap()).unwrap();
        }
        let rows=approved_findings(&release).unwrap();
        let mut replies=Vec::new();
        for r in b.replies.values(){
            if !matches!(r.decision,clauses::Decision::Select(_)){continue}
            let id=r.input.iter().map(|n|format!("{n:02x}")).collect::<String>();
            let task=batch.iter().find(|t|t.input==id).unwrap();
            let (target,status)=discovery.check(task.focus,r).unwrap();
            let d=target.unwrap();
            assert!(rows.iter().any(|s|s.from==task.focus.blob&&s.line==task.focus.line&&s.kind==task.focus.kind&&s.status==status&&s.to.as_ref()==Some(&d.blob)&&s.target_line==Some(d.line)));
            replies.push((task.focus.path.clone(),task.focus.line,d.path.clone(),d.line,status));
        }
        println!("eligible {} selected {} {:?}",batch.len(),replies.len(),replies.iter().take(5).collect::<Vec<_>>());
        if env::var_os("TRIAI_AGENT_RESPONSE").is_some(){assert!(!replies.is_empty())}
    }

    struct Counting(FileSizes,Arc<AtomicUsize>);
    impl Producer for Counting{
        fn inventory(&self)->bool{self.0.inventory()}
        fn policy(&self)->Policy{self.0.policy()}
        fn units(&self,c:&Capture)->Result<Vec<Unit>,Failure>{self.0.units(c)}
        fn facts(&mut self,s:Source<'_>,c:&dyn Fn()->bool)->Result<Vec<Fact>,Failure>{
            self.1.fetch_add(1,Ordering::Relaxed);
            self.0.facts(s,c)
        }
    }

    #[test]
    fn inventory_keeps_mounts_distinct_and_excludes_unselected_files(){
        use triai_core::workspace::{Snapshot,Target,snapshot::Publication};
        let (_root,registry)=repo();
        let mut task=plan(&registry);
        let mut inputs=task.snapshot.inputs().clone();
        inputs.dependencies.insert("api".into(),Mount{
            repository:"app".into(),selection:Selection::Commit(task.snapshot.root().commit.clone()),
        });
        task.snapshot=inputs.resolve(|m|registry.resolve(m).ok()).unwrap();
        task.generation=17;
        let files=vec![file("one"),File{slot:Some("api".into()),..file("one")}];
        let package=Builder::new(FileSizes::new(files.clone())).build(
            &task,&registry,&History::default(),"pinned",&||false
        ).unwrap();
        package.verify_evidence(&FileSizeVerifier).unwrap();
        let expected=Publication{
            release:"pinned".into(),review_manifest:"empty/1".into(),runs:Default::default(),
            target:Target{generation:17,fingerprint:task.snapshot.fingerprint()},
        };
        let manifest=task.snapshot.archive(&expected).unwrap();
        let manifest_id=&package.objects.iter().find(|(_,bytes)|bytes==&manifest).unwrap().0;
        assert_eq!(Snapshot::restore(&manifest,&expected).unwrap(),task.snapshot);
        assert_eq!(package.objects.len(),2);
        assert!(package.objects.iter().any(|(_,bytes)|bytes==b"content"));
        assert_eq!(package.rows.iter().filter(|r|r.0=="byteSize").count(),1);
        let file_rows=package.rows.iter().filter(|r|r.0=="fileIn").map(|r|&r.1).collect::<Vec<_>>();
        assert_eq!(file_rows.len(),2);
        assert_eq!(file_rows[0][0],file_rows[1][0]);
        assert_eq!(file_rows[0][3],file_rows[1][3]);
        assert_ne!(file_rows[0][1],file_rows[1][1]);
        assert_ne!(file_rows[0][2],file_rows[1][2]);
        let paths=package.dictionary.iter().filter(|(_,kind,_)|kind=="path")
            .map(|(_,_,value)|value.clone()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(paths,files.iter().map(|f|identity_key(&[file_id(f).unwrap()])).collect());
        let mut count=0;
        for ((table,_),object,start,end,origin) in &package.sources{
            if table=="byteSize"{continue}
            assert!(matches!(table.as_str(),"validTarget"|"fileIn"|"targetUnit"|"memberOf"|"buildPath"));
            assert_eq!(object,manifest_id);
            assert_eq!(*start,package::Nat::from(0));
            assert_eq!(*end,package::Nat::from(manifest.len() as u64));
            assert_eq!(*origin,identity_key(&["inventory","1"]));
            count+=1;
        }
        assert_eq!(count,9);
        let mut forged=package.clone();
        forged.sources.iter_mut().find(|s|s.0.0=="byteSize").unwrap().4=identity_key(&["inventory","1"]);
        assert!(forged.verify_evidence(&FileSizeVerifier).is_err());
        let mut partial=package.clone();
        partial.rows.retain(|r|r.0!="targetUnit");
        partial.sources.retain(|s|s.0.0!="targetUnit");
        assert!(partial.verify_evidence(&FileSizeVerifier).is_err());
    }

    #[test]
    fn clean_units_still_get_a_new_publication_manifest(){
        let (_root,registry)=repo();
        let mut task=plan(&registry);
        let count=Arc::new(AtomicUsize::new(0));
        let mut builder=Builder::new(Counting(FileSizes::new(vec![file("one")]),count.clone()));
        let mut history=History::default();
        let first=builder.build(&task,&registry,&history,"first",&||false).unwrap();
        history.accept_verified(&serde_json::to_vec(&first).unwrap(),&FileSizeVerifier).unwrap();
        task.previous=Some(Published{commit:task.snapshot.root().commit.clone(),
            fingerprint:task.snapshot.fingerprint(),release:"first".into(),published_at:1});
        task.generation=2;
        task.mode=Mode::InputsChanged;
        let next=builder.build(&task,&registry,&history,"second",&||false).unwrap();
        assert_eq!(count.load(Ordering::Relaxed),1);
        assert_eq!(next.rows,first.rows);
        let expected=task.snapshot.archive(&assembly::publication(&task,"second",&task.snapshot.fingerprint())).unwrap();
        assert!(next.objects.iter().any(|(_,bytes)|bytes==&expected));
        assert!(!first.objects.iter().any(|(_,bytes)|bytes==&expected));
        next.verify_evidence(&FileSizeVerifier).unwrap();
    }

    #[test]
    fn pinned_bytes_and_incremental_package_match_full_build(){
        let (root,registry)=repo();
        let first=plan(&registry);
        fs::write(root.0.join("one"),b"next").unwrap();
        root.git(&["commit","-qam","changed"]);
        fs::write(root.0.join("one"),b"uncommitted").unwrap();
        let sizes=||FileSizes::new(vec![file("one"),file("two")]);
        let count=Arc::new(AtomicUsize::new(0));
        let mut builder=Builder::new(Counting(sizes(),count.clone()));
        let mut history=History::default();
        let a=builder.build(&first,&registry,&history,"a",&||false).unwrap();
        assert_eq!(count.load(Ordering::Relaxed),2);
        assert!(a.objects.iter().any(|(_,bytes)|bytes==b"content"));
        assert!(history.head().is_none());
        history.accept_verified(&serde_json::to_vec(&a).unwrap(),&FileSizeVerifier).unwrap();
        let mut second=plan(&registry);
        second.generation=2;
        second.mode=Mode::FastForward;
        second.previous=Some(Published{commit:first.snapshot.root().commit.clone(),
            fingerprint:first.snapshot.fingerprint(),release:"a".into(),published_at:1});
        let b=builder.build(&second,&registry,&history,"b",&||false).unwrap();
        assert_eq!(count.load(Ordering::Relaxed),3);
        assert_eq!(b.parent.as_deref(),Some("a"));
        assert_eq!(b,Builder::new(sizes()).build(&second,&registry,&history,"b",&||false).unwrap());
        assert!(b.objects.iter().any(|(_,bytes)|bytes==b"next"));
        assert_eq!(b.rows.iter().filter(|r|r.0=="byteSize").count(),2);
        assert_eq!(b.rows.len(),11);
        b.verify_evidence(&FileSizeVerifier).unwrap();
        let mut tampered=b.clone();
        tampered.objects[0].1[0]^=1;
        assert!(tampered.verify_evidence(&FileSizeVerifier).is_err());
        // A detached candidate never becomes the new published baseline.
        builder.build(&second,&registry,&history,"retry",&||false).unwrap();
        assert_eq!(count.load(Ordering::Relaxed),5);
        assert_eq!(history.head(),Some("a"));
    }
    #[test]
    fn git_dag_jumps_match_clean_packages() {
        // Discover the complete input set at each captured revision. A static
        // allowlist would conceal stale paths after a deletion or rename.
        struct TrackedFiles;
        impl Producer for TrackedFiles {
            fn inventory(&self) -> bool { true }
            fn policy(&self) -> Policy { FileSizes::new(vec![]).policy() }
            fn units(&self, capture: &Capture) -> Result<Vec<Unit>, Failure> {
                FileSizes::new(capture.language_files(&|| false)?).units(capture)
            }
            fn facts(&mut self, source: Source<'_>, cancel: &dyn Fn() -> bool) -> Result<Vec<Fact>, Failure> {
                FileSizes::new(vec![]).facts(source, cancel)
            }
        }

        let (root, registry) = repo();
        let head = || root.git(&["rev-parse", "HEAD"]);
        let commit = |message: &str| {
            root.git(&["add", "-A"]);
            root.git(&["commit", "-qm", message]);
            head()
        };
        fs::write(root.0.join("stable.cj"), b"let a = 1").unwrap();
        fs::write(root.0.join("old.cj"), b"let b = 2").unwrap();
        fs::write(root.0.join("remove.ets"), b"const c = 3;").unwrap();
        let base = commit("base files");
        // Same byte count, different evidence.
        fs::write(root.0.join("stable.cj"), b"let a = 9").unwrap();
        let edit = commit("edit");
        fs::write(root.0.join("stable.cj"), b"let a = 1").unwrap();
        let restored = commit("restore");
        assert_eq!(root.git(&["rev-parse", "HEAD^{tree}"]), root.git(&["rev-parse", "HEAD~2^{tree}"]));
        root.git(&["checkout", "-qb", "side"]);
        fs::write(root.0.join("side.ets"), b"const d = 4;").unwrap();
        let right = commit("add on side");
        root.git(&["checkout", "-q", "main"]);
        root.git(&["mv", "old.cj", "renamed.cj"]);
        root.git(&["rm", "remove.ets"]);
        let left = commit("rename and delete on main");
        root.git(&["merge", "--no-ff", "-m", "merge both histories", "side"]);
        let merge = head();
        assert_eq!(root.git(&["show", "-s", "--format=%P", "HEAD"]), format!("{left} {right}"));

        use Mode::{FastForward, Initial, RecheckBaseline};
        let mut builder = Builder::new(TrackedFiles);
        let mut history = History::default();
        let mut previous = None;
        // target, scheduler mode, live paths, recomputed paths, withdrawn paths
        let visits = [
            (&base, Initial, 3, 3, 0),
            (&edit, FastForward, 3, 1, 0),
            (&restored, FastForward, 3, 1, 0),
            (&base, RecheckBaseline, 3, 0, 0),
            (&restored, FastForward, 3, 0, 0),
            (&left, FastForward, 2, 1, 2),
            (&merge, FastForward, 3, 1, 0),
            (&right, RecheckBaseline, 4, 2, 1),
            (&merge, FastForward, 3, 1, 2),
            (&base, RecheckBaseline, 3, 2, 2),
            (&merge, FastForward, 3, 2, 2),
            (&left, RecheckBaseline, 2, 0, 1),
            (&right, RecheckBaseline, 4, 3, 1),
        ];
        for (index, (target, mode, live, dirty, withdrawn)) in visits.into_iter().enumerate() {
            // Keep the checkout at the merge even while the tracked ref moves.
            root.git(&["update-ref", "refs/heads/main", target]);
            let mut task = plan(&registry);
            assert_eq!(&task.snapshot.root().commit, target);
            task.mode = mode;
            task.generation = index as u64 + 1;
            task.previous = previous;
            let release = format!("visit-{index}");
            let (package, delta) = builder.build_tracked(&task, &registry, &history, &release, &|| false).unwrap();
            // Identical publication coordinates and dictionary history make
            // even object IDs and evidence spans directly comparable.
            let clean = Builder::new(TrackedFiles).build(&task, &registry, &history, &release, &|| false).unwrap();
            assert_eq!(package, clean, "{release} at {target}");
            assert_eq!(package.rows.iter().filter(|r| r.0 == "fileIn").count(), live, "{release}");
            assert_eq!(delta.recomputed.len(), dirty, "{release}");
            assert_eq!(delta.withdrawn.len(), withdrawn, "{release}");
            assert_eq!(delta.base.as_deref(), if mode != Initial { history.head() } else { None });
            history.accept_verified(&serde_json::to_vec(&package).unwrap(), &FileSizeVerifier).unwrap();
            previous = Some(Published {
                commit: target.clone(),
                fingerprint: task.snapshot.fingerprint(),
                release,
                published_at: task.generation,
            });
        }
    }

    #[test]
    fn missing_revoked_cancelled_or_stale_never_publish(){
        let (_root,mut registry)=repo();
        let p=plan(&registry);
        let mut h=History::default();
        let mut builder=Builder::new(FileSizes::new(vec![file("one")]));
        assert_eq!(builder.build(&p,&registry,&h,"a",&||true),Err(Failure::Cancelled));
        let mut absent=Builder::new(FileSizes::new(vec![file("deleted")]));
        assert_eq!(absent.build(&p,&registry,&h,"a",&||false),Err(Failure::Missing));
        let a=builder.build(&p,&registry,&h,"a",&||false).unwrap();
        h.accept_verified(&serde_json::to_vec(&a).unwrap(),&FileSizeVerifier).unwrap();
        assert_eq!(builder.build(&p,&registry,&h,"b",&||false),Err(Failure::Cancelled));
        registry.revoke("app");
        assert_eq!(builder.build(&p,&registry,&History::default(),"a",&||false),Err(Failure::Unauthorized));
    }
}
