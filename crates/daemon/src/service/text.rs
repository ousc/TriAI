//! Standalone, opt-in indexing. A read permission allows matching only
//! policy-selected intervals, never fetching their raw bytes. The daemon
//! authenticates the whole policy again before delivering a reply.
//!
//! Build the Linux x86_64 daemon and its reader with native,search-text.
//! In the owner-only TRIAI_STORE/policy.json, next to workspace, replay and
//! approved, set text_search to an array of selections like
//! [{"release":"a","build":"linux-debug","spans":[{"entity":256,
//! "kind":"document","object":"doc-a","lo":0,"hi":6}]}].
//! Each selection references an approved, published package, a dictionary
//! entity and a half-open UTF-8 byte range in an archived object. No filesystem
//! paths are accepted. Restart after editing policy. Omit the array to disable
//! indexing. The private search-text directory may retain old generations.
//! A selection may pin a local model installation using vector_manifest
//! (lowercase SHA-256). Without a registered backend it remains text-only.
use super::{Error,Policy,RULES,SearchProvider,Service,TTL,digest,failure};
use crate::{protocol::{Request,Scope},retrieval::Search};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{
    collections::{BTreeMap,BTreeSet},fs,os::unix::fs::{DirBuilderExt,MetadataExt},
    path::{Path,PathBuf},sync::{Arc,OnceLock,Weak,atomic::{AtomicBool,Ordering}},
    thread::JoinHandle,time::Instant,
};
use triai_core::{
    package::{EvidenceVerifier,Nat,Package},session::Grant,
    search::{self,Index,Mode,TextConfig,VectorConfig},
};
use triai_search::{
    catalog::Catalog,chunks::{Corpus,Span},text::{Text,TOKENIZER},
};
use triai_store::catalog::Catalog as _;

/// Trusted host adapter. Verify the approved model manifest and all assets
/// before returning a ready configuration. A missing partition or model
/// during search must return IndexNotReady, never results from another scope.
pub trait VectorBackend: Send + Sync {
    /// The callback re-reads the startup authority. Check it before each
    /// model input and at publication, including reuse of an existing index.
    fn prepare(&self, root:&Path, catalog:&Catalog, corpus:&Corpus, manifest:&str,
               generation:&str, authorized:&dyn Fn()->bool)
        -> Result<(VectorConfig,Box<dyn VectorPartition>),Error>;
}

/// Owned only by the prepared generation. It cannot select a different
/// catalogue at query time or outlive the provider through a global registry.
pub trait VectorPartition: Send + Sync {
    fn search(&self, corpus:&Corpus, job:&search::Job, text:&str,
              authorized:&dyn Fn()->bool) -> Result<search::Batch,Error>;
}

static VECTOR: OnceLock<Arc<dyn VectorBackend>> = OnceLock::new();

/// Register before opening services. Existing generations never gain a new
/// channel from a late registration, and a live adapter cannot be replaced.
pub fn register_vector(backend:Arc<dyn VectorBackend>) -> Result<(),Error> {
    VECTOR.set(backend).map_err(|_| Error::Forbidden)
}

#[derive(Clone,Deserialize,Serialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection{
    release:String,
    build:String,
    spans:Vec<Span>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    vector_manifest:Option<String>,
}

pub(super) fn validate(policy:&Policy)->Result<(),Error>{
    let mut releases=BTreeSet::new();
    for entry in &policy.text_search{
        if entry.release.trim().is_empty() || !policy.approved.contains_key(&entry.release)
            || !releases.insert(&entry.release) || entry.build.trim().is_empty()
            || entry.vector_manifest.as_ref().is_some_and(|pin|
                pin.len()!=64 || !pin.bytes().all(|b|matches!(b,b'0'..=b'9'|b'a'..=b'f')))
            || entry.spans.is_empty() || entry.spans.iter().any(|span|span.lo>=span.hi){
            return Err(Error::Forbidden)
        }
    }
    Ok(())
}

struct Generation{
    corpus:Corpus,
    config:TextConfig,
    vector:OnceLock<Prepared>,
}
struct Prepared{
    config:VectorConfig,
    partition:Box<dyn VectorPartition>,
    entities:BTreeSet<Nat>,
}
struct Authority {
    watch:Weak<super::PolicyWatch>,
    root:PathBuf,
    policy:Policy,
    stopping:AtomicBool,
}
impl Authority {
    fn valid(&self)->bool {
        !self.stopping.load(Ordering::Acquire)
            && self.watch.upgrade().is_some_and(|w|w.initial(&self.root,&self.policy).is_ok())
            && !self.stopping.load(Ordering::Acquire)
    }
}
struct Local{
    catalog:Catalog,
    generations:Arc<BTreeMap<String,Generation>>,
    authority:Arc<Authority>,
    worker:Option<JoinHandle<()>>,
}
impl Drop for Local {
    fn drop(&mut self) {
        // The worker owns only the generation data and authorization state.
        // It cannot keep this provider alive or join itself on last release.
        self.authority.stopping.store(true,Ordering::Release);
        if self.worker.take().is_some_and(|worker|worker.join().is_err()) {
            eprintln!("triAI: vector preparation failed");
        }
    }
}

fn catalog(root:&Path)->Result<Catalog,Error>{
    let path=root.join("search-text");
    match fs::DirBuilder::new().mode(0o700).create(&path){
        Ok(())=>{}
        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{}
        Err(_)=>return Err(Error::Internal),
    }
    let meta=path.symlink_metadata().map_err(|_|Error::Forbidden)?;
    if !meta.is_dir() || meta.mode()&0o077!=0 || meta.uid()!=rustix::process::geteuid().as_raw(){
        return Err(Error::Forbidden)
    }
    Catalog::open(&path).map_err(|_|Error::Internal)
}

impl<V:EvidenceVerifier+Send+Sync> Service<V>{
    pub(super) fn configure_search(self)->Result<Self,Error>{
        if self.policy.text_search.is_empty(){return Ok(self)}
        let grant=self.catalog.connect("text-bootstrap".into()).map_err(failure)?;
        let generations=self.read_selections(&grant);
        self.catalog.revoke(&grant).map_err(failure)?;
        let generations=generations?;
        // Validate the complete policy before indexing the first selection.
        self.initial_policy()?;
        let catalog=catalog(&self.root)?;
        for selection in &self.policy.text_search{
            self.initial_policy()?;
            let generation=generations.get(&selection.release).ok_or(Error::Forbidden)?;
            let c=&generation.corpus;
            let cfg=&generation.config;
            // A damaged immutable generation must not be overwritten. A
            // missing generation can be built; failed builds remain unavailable.
            if Text::open(&catalog,c,cfg).is_err() && Text::build(&catalog,c,cfg).is_err(){
                eprintln!("triAI: text index unavailable");
            }
        }
        let authority=Arc::new(Authority{watch:Arc::downgrade(&self.watch),root:self.root.clone(),
            policy:self.policy.clone(),stopping:AtomicBool::new(false)});
        let mut local=Local{catalog,generations:Arc::new(generations),authority,worker:None};
        if let Some(backend)=VECTOR.get().filter(|_|self.policy.text_search.iter()
                .any(|s|s.vector_manifest.is_some())){
            // The desktop must be able to query text while a large model is
            // still indexing. One builder per service, one publication per
            // generation. Previously issued cursors retain their frozen rank.
            let authority=Arc::clone(&local.authority);
            let generations=Arc::clone(&local.generations);
            let catalog=local.catalog.clone();
            let build=move || -> Result<(),Error>{
                let authorized=||authority.valid();
                for selection in &authority.policy.text_search {
                    let Some(pin)=&selection.vector_manifest else{continue};
                    if !authorized(){return Err(Error::Forbidden)}
                    let generation=generations.get(&selection.release).ok_or(Error::Forbidden)?;
                    let c=&generation.corpus;
                    let id=&generation.config.generation;
                    let result=backend.prepare(&authority.root,&catalog,c,pin,id,&authorized);
                    if !authorized(){return Err(Error::Forbidden)}
                    match result {
                        Err(Error::Forbidden|Error::Unauthorized)=>return Err(Error::Forbidden),
                        Ok((config,partition)) if &config.generation==id && config.chunker==c.chunker()
                            && config.distance=="cosine" && (1..=65536).contains(&config.dimensions)
                            && !config.model.trim().is_empty() && !config.tokenizer.trim().is_empty()=>{
                            let entities=c.chunks().iter().map(|chunk|chunk.span.entity.clone()).collect();
                            if !authorized(){return Err(Error::Forbidden)}
                            generation.vector.set(Prepared{config,partition,entities}).map_err(|_|Error::Internal)?;
                        }
                        _=>eprintln!("triAI: vector index unavailable"),
                    }
                }
                Ok(())
            };
            if std::env::var_os("TRIAI_OWNER_PID").is_some(){
                local.worker=Some(std::thread::Builder::new().name("vector-index".into()).spawn(move ||{
                    if build().is_err(){eprintln!("triAI: vector preparation stopped");}
                }).map_err(|_|Error::Internal)?);
            }else{
                build()?;
            }
        }
        Ok(self.with_search(Arc::new(local)))
    }

    fn read_selections(&self,grant:&Grant)->Result<BTreeMap<String,Generation>,Error>{
        let mut generations=BTreeMap::new();
        for selection in &self.policy.text_search{
            self.authorize(grant)?;
            let pin=self.catalog.pin(grant,&selection.release,RULES,Instant::now()+TTL).map_err(failure)?;
            let p=self.catalog.read(grant,&pin).map_err(failure)?;
            if p.release!=selection.release || p.schema!=RULES || !self.policy.allows(&p){
                return Err(Error::Forbidden)
            }
            let entities:BTreeSet<_>=p.dictionary.iter().map(|(id,_,_)|id).collect();
            if selection.spans.iter().any(|span|!entities.contains(&span.entity)){
                return Err(Error::BadSource)
            }
            let scope=search::Scope{
                workspace:self.policy.workspace.clone(),release:p.release.clone(),rules:p.schema.clone(),
                build:selection.build.clone(),manifest:digest(&p)?,
            };
            let corpus=Corpus::build(&scope,&p,"policy/1",4096,selection.spans.iter().cloned())
                .map_err(|_|Error::BadSource)?;
            // Narrowing the policy must not reopen a broader generation.
            let bytes=serde_json::to_vec(selection).map_err(|_|Error::Internal)?;
            let config=TextConfig{tokenizer:TOKENIZER.into(),chunker:corpus.chunker().into(),
                generation:format!("{:x}",Sha256::digest(bytes))};
            generations.insert(p.release,Generation{corpus,config,vector:OnceLock::new()});
        }
        Ok(generations)
    }
}

impl SearchProvider for Local{
    fn text_ready(&self,workspace:&str,release:&str)->bool{
        workspace==self.authority.policy.workspace && self.authority.policy.approved.contains_key(release) &&
            self.generations.get(release).is_some_and(|generation|
                Text::open(&self.catalog,&generation.corpus,&generation.config).is_ok())
    }
    fn search(&self,p:&Package,scope:&Scope<'_>,req:&Request,authorization:&str)->Result<Value,Error>{
        let policy=&self.authority.policy;
        if scope.workspace!=policy.workspace || req.args["release"]!=p.release{
            return Err(Error::Forbidden)
        }
        let mode=match req.args["mode"].as_str(){
            Some("text")=>Mode::Text,Some("exact")=>Mode::Exact,
            Some("hybrid")=>Mode::Hybrid,Some("vector")=>Mode::Vector,
            _=>return Err(Error::BadQuery),
        };
        let request=search::Request{
            text:req.args["text"].as_str().ok_or(Error::BadQuery)?,mode,authorization,window:"first",
            limit:u8::try_from(req.args["limit"].as_u64().unwrap_or(100)).map_err(|_|Error::BadQuery)?,
        };
        let generation=self.generations.get(&p.release);
        let reader=generation.filter(|_|matches!(mode,Mode::Text|Mode::Hybrid))
            .and_then(|g|Text::open(&self.catalog,&g.corpus,&g.config).ok());
        // Releases outside the allowlist have dictionary lookup only.
        let dictionary=search::Scope{workspace:policy.workspace.clone(),release:p.release.clone(),
            rules:p.schema.clone(),build:"dictionary".into(),
            manifest:policy.approved.get(&p.release).ok_or(Error::Forbidden)?.clone()};
        let missing=TextConfig{tokenizer:TOKENIZER.into(),chunker:String::new(),generation:String::new()};
        let (index,config)=generation.map_or((&dictionary,&missing),|g|(g.corpus.scope(),&g.config));
        let state=if reader.is_some(){Index::Ready(index.clone(),config.clone())}else{Index::Missing};
        let missing_vector=VectorConfig{model:String::new(),tokenizer:String::new(),chunker:String::new(),
            dimensions:0,distance:String::new(),generation:String::new()};
        let prepared=generation.and_then(|g|g.vector.get().map(|v|(&g.corpus,v)));
        let vector=prepared.map_or(&missing_vector,|(_,v)|&v.config);
        let readiness=if prepared.is_some() && matches!(mode,Mode::Vector|Mode::Hybrid){
            Index::Ready(index.clone(),vector.clone())
        }else{Index::Missing};
        let labels=p.dictionary.iter().map(|(id,_,label)|(id.clone(),label.clone())).collect();
        let run=|availability:&Index<VectorConfig>|{
            Search{package:p,index,text:(config,&state),vector:(vector,availability),labels:&labels}
                .run(scope,&request,|job|match &job.source{
                    search::Source::Text(_)=>reader.as_ref().ok_or(Error::IndexNotReady)?
                        .search(job,request.text).map(|(batch,_)|batch).map_err(|_|Error::Internal),
                    search::Source::Vector(expected)=>{
                        let (corpus,v)=prepared.ok_or(Error::IndexNotReady)?;
                        if job.scope!=*corpus.scope() || expected!=&v.config{return Err(Error::Forbidden)}
                        let authorized=||self.authority.valid();
                        if !authorized(){return Err(Error::Forbidden)}
                        let result=v.partition.search(corpus,job,request.text,&authorized);
                        if !authorized(){return Err(Error::Forbidden)}
                        let batch=result?;
                        if &batch.job!=job || batch.ranked.iter().any(|(id,_)|!v.entities.contains(id)){
                            return Err(Error::BadSource)
                        }
                        Ok(batch)
                    }
                    search::Source::Exact=>Err(Error::Internal),
                })
        };
        // Loss of a ready partition requires a fresh plan so the coverage
        // reflects the missing channel. Do not mask authorization errors.
        let mut result=match run(&readiness){
            Err(Error::IndexNotReady) if mode==Mode::Hybrid && matches!(readiness,Index::Ready(..))=>
                run(&Index::Missing)?,
            result=>result?,
        };
        // Canonical dictionary keys alone do not cover all aliases.
        if mode==Mode::Exact{result["coverage"]=Value::from("partial");}
        Ok(result)
    }
}
