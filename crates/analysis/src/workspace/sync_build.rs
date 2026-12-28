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
pub struct FileSizes(Vec<File>);
impl FileSizes{
    pub fn new(files:Vec<File>)->Self{Self(files)}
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
fn load(plan:&Plan,registry:&Registry)->Result<Capture,Failure>{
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
    Capture::from_snapshot(registry,pinned).map_err(|e|match e{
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
pub struct Builder{
    producer:Box<dyn Producer+Send>,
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
        Self{producer:Box::new(producer),syntax,cache:BTreeMap::new(),latest:BTreeMap::new()}
    }
    pub fn syntax_verifier(&self,authorized:impl Fn()->bool+Send+Sync+'static)
        ->Option<super::sync_language::SyntaxVerifier>{
        self.syntax.as_ref().map(|r|r.verifier(authorized))
    }
    pub(super) fn syntax_matches(&self,verifier:&super::sync_language::SyntaxVerifier)->bool{
        self.syntax.as_ref().is_some_and(|r|r.matches(verifier))
    }
    pub fn clear(&mut self){self.cache.clear();}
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
        let capture=load(plan,registry)?;
        check(cancelled)?;
        let baseline=self.cache.get(&key).filter(|b|{
            matches!(plan.mode,Mode::FastForward|Mode::InputsChanged) &&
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
        let package=publish::prepare(history,release,&policy,&captured).map_err(|_|Failure::Build)?;
        check(cancelled)?;
        let delta=summarize(baseline,&package,&traces,recomputed)?;
        captured.truncate(units.len());
        let facts=units.into_iter().zip(captured).map(|(unit,out)|(unit.id,out.facts)).collect();
        let sources=package.sources.clone();
        check(cancelled)?;
        if self.latest.get(&key)!=Some(&target){return Err(Failure::Cancelled)}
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
