//! One local LanceDB table per release and embedding configuration. A caller
//! supplies embeddings from the isolated worker, never from the query engine.
use crate::{
    catalog::{Catalog,Key,Lease},
    chunks::{Chunk,Corpus},
};
use arrow_array::{Array,FixedSizeListArray,Float32Array,RecordBatch,RecordBatchIterator,StringArray,types::Float32Type};
use arrow_schema::{DataType,Field,Schema};
use futures::TryStreamExt;
use lancedb::{DistanceType,query::{ExecutableQuery,QueryBase}};
use std::{collections::{BTreeMap,BTreeSet},path::Path,sync::Arc};
use triai_core::{package::Nat,search::{Batch,Coverage,Job,Source,VectorConfig}};

pub type Result<T>=std::result::Result<T,Box<dyn std::error::Error+Send+Sync>>;
const TABLE:&str="fragments";

fn key(corpus:&Corpus,cfg:&VectorConfig)->Result<Key>{
    if cfg.chunker!=corpus.chunker() || cfg.distance!="cosine" || cfg.model.trim().is_empty()
        || cfg.generation.trim().is_empty() || cfg.tokenizer.trim().is_empty()
        || !(1..=65536).contains(&cfg.dimensions) || corpus.chunks().is_empty(){
        return Err("invalid vector generation".into());
    }
    Ok(Key::new(corpus.scope(),&Source::Vector(cfg.clone()))?)
}

fn validate(values:&[f32],dim:usize)->Result<()>{
    if values.len()!=dim || !values.iter().all(|x|x.is_finite()) || values.iter().all(|x|*x==0.0){
        return Err("invalid cosine embedding".into());
    }
    Ok(())
}

fn uri(path:&Path)->Result<String>{
    let value=path.to_str().ok_or("non-UTF8 LanceDB path")?;
    #[cfg(windows)]
    {
        use std::path::{Component,Prefix};
        // A bare drive letter parses as a URI scheme and the verbatim prefix
        // contains a query delimiter. Only encode an absolute local disk path.
        let path=Path::new(value.strip_prefix(r"\\?\").unwrap_or(value));
        if !path.is_absolute() || !matches!(path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))){
            return Err("non-local LanceDB path".into())
        }
        let url=url::Url::from_file_path(path).map_err(|_|"invalid LanceDB path")?;
        if url.host_str().is_some(){return Err("remote LanceDB host".into())}
        Ok(url.to_string())
    }
    #[cfg(not(windows))]
    {Ok(value.to_owned())}
}

fn strings<'a>(batch:&'a RecordBatch,name:&str)->Result<&'a StringArray>{
    batch.column_by_name(name).and_then(|array|array.as_any().downcast_ref::<StringArray>())
        .filter(|a|a.null_count()==0).ok_or_else(||"invalid LanceDB identity column".into())
}

pub struct Vector<'a>{
    corpus:&'a Corpus,
    config:VectorConfig,
    entities:BTreeMap<&'a str,&'a Nat>,
    table:lancedb::Table,
    _lease:Lease,
}

#[derive(Debug)]
pub struct Hit{
    pub chunk:String,
    pub entity:Nat,
    pub distance:f32,
}

impl<'a> Vector<'a>{
    pub async fn build(catalog:&Catalog,corpus:&'a Corpus,cfg:&VectorConfig,embed:impl FnMut(&Chunk)->Result<Vec<f32>>)->Result<Self>{
        Self::build_guarded(catalog, corpus, cfg, embed, || true).await
    }
    pub async fn build_guarded(catalog:&Catalog,corpus:&'a Corpus,cfg:&VectorConfig,
        mut embed:impl FnMut(&Chunk)->Result<Vec<f32>>,authorized:impl Fn()->bool)->Result<Self>{
        let check = || -> std::io::Result<()> {
            if authorized() { Ok(()) } else { Err(std::io::ErrorKind::PermissionDenied.into()) }
        };
        check()?;
        let stage=catalog.begin(key(corpus,cfg)?)?;
        let dim=i32::try_from(cfg.dimensions)?;
        let schema=Arc::new(Schema::new(vec![
            Field::new("chunk",DataType::Utf8,false),
            Field::new("entity",DataType::Utf8,false),
            Field::new("vector",DataType::FixedSizeList(Arc::new(Field::new("item",DataType::Float32,true)),dim),false),
        ]));
        let mut vectors=Vec::new();
        for chunk in corpus.chunks(){
            check()?;
            let values=embed(chunk)?;
            check()?;
            validate(&values,cfg.dimensions)?;
            vectors.push(Some(values.into_iter().map(Some)));
        }
        let batch=RecordBatch::try_new(schema.clone(),vec![
            Arc::new(StringArray::from_iter_values(corpus.chunks().iter().map(|c|&c.id))),
            Arc::new(StringArray::from_iter_values(corpus.chunks().iter().map(|c|c.span.entity.to_string()))),
            Arc::new(FixedSizeListArray::from_iter_primitive::<Float32Type,_,_>(vectors,dim)),
        ])?;
        check()?;
        {
            let db=lancedb::connect(&uri(stage.path())?).execute().await?;
            check()?;
            let records=RecordBatchIterator::new(vec![Ok(batch)],schema);
            let table=db.create_table(TABLE,records).execute().await?;
            if table.count_rows(None).await?!=corpus.chunks().len(){
                return Err("incomplete vector table".into());
            }
        }
        check()?;
        let manifest=stage.manifest()?;
        check()?;
        let lease=stage.commit_guarded(&manifest,&authorized)?;
        check()?;
        let reader=Self::checked(lease,corpus,cfg).await?;
        check()?;
        Ok(reader)
    }
    pub async fn open(catalog:&Catalog,corpus:&'a Corpus,cfg:&VectorConfig)->Result<Self>{
        let lease=catalog.lease(&key(corpus,cfg)?)?.ok_or("missing vector partition")?;
        Self::checked(lease,corpus,cfg).await
    }
    async fn checked(lease:Lease,corpus:&'a Corpus,cfg:&VectorConfig)->Result<Self>{
        let db=lancedb::connect(&uri(lease.path())?).execute().await?;
        let table=db.open_table(TABLE).execute().await?;
        let entities:BTreeMap<_,_>=corpus.chunks().iter().map(|c|(c.id.as_str(),&c.span.entity)).collect();
        if entities.len()!=corpus.chunks().len(){return Err("duplicate corpus chunk identity".into());}
        let mut seen=BTreeSet::new();
        let mut stream=table.query().execute().await?;
        while let Some(batch)=stream.try_next().await?{
            let keys=strings(&batch,"chunk")?;
            let ids=strings(&batch,"entity")?;
            let values=batch.column_by_name("vector").and_then(|a|a.as_any().downcast_ref::<FixedSizeListArray>()).ok_or("missing vectors")?;
            if values.null_count()!=0 || values.value_length() as usize!=cfg.dimensions{
                return Err("incomplete vectors".into());
            }
            for i in 0..batch.num_rows(){
                let (&chunk,entity)=entities.get_key_value(keys.value(i)).ok_or("unknown vector chunk")?;
                if entity.to_string()!=ids.value(i) || !seen.insert(chunk){
                    return Err("vector partition identity mismatch".into());
                }
                let value=values.value(i);
                let v=value.as_any().downcast_ref::<Float32Array>().filter(|a|a.null_count()==0).ok_or("invalid vector")?;
                validate(v.values().as_ref(),cfg.dimensions)?;
            }
        }
        if seen.len()!=entities.len(){return Err("missing vectors".into());}
        Ok(Self{corpus,config:cfg.clone(),entities,table,_lease:lease})
    }
    pub async fn search(&self,job:&Job,embedding:&[f32],limit:usize)->Result<(Batch,Vec<Hit>)>{
        if job.scope!=*self.corpus.scope()||job.source!=Source::Vector(self.config.clone())||limit==0{
            return Err("wrong vector job".into());
        }
        validate(embedding,self.config.dimensions)?;
        let ids=&self.entities;
        let mut stream=self.table.query().nearest_to(embedding)?.distance_type(DistanceType::Cosine)
            .limit(limit.min(ids.len())).execute().await?;
        let mut hits=Vec::new();
        let mut returned=BTreeSet::new();
        while let Some(batch)=stream.try_next().await?{
            let keys=strings(&batch,"chunk")?;
            let distances=batch.column_by_name("_distance").and_then(|a|a.as_any().downcast_ref::<Float32Array>())
                .filter(|a|a.null_count()==0).ok_or("missing distances")?;
            for i in 0..batch.num_rows(){
                let chunk=keys.value(i);
                let distance=distances.value(i);
                if !distance.is_finite() || !returned.insert(chunk.to_owned()){
                    return Err("invalid vector result".into());
                }
                hits.push(Hit{chunk:chunk.into(),entity:(*ids.get(chunk).ok_or("unknown vector hit")?).clone(),distance});
            }
        }
        if hits.len()!=limit.min(ids.len()){return Err("incomplete vector query".into());}
        hits.sort_by(|a,b|a.distance.total_cmp(&b.distance).then(a.entity.cmp(&b.entity)).then(a.chunk.cmp(&b.chunk)));
        let mut seen=BTreeSet::new();
        let ranked=hits.iter().filter(|h|seen.insert(h.entity.clone())).map(|h|(h.entity.clone(),f64::from(h.distance))).collect();
        let coverage=if hits.len()==ids.len(){Coverage::Complete}else{Coverage::Partial};
        Ok((Batch{job:job.clone(),coverage,ranked},hits))
    }
}

/// Bind a worker to the same model revision used while building the index.
/// A digest change requires a new generation, even if dimensions agree.
pub struct LocalEncoder<'a>{
    root:&'a Path,
    manifest:&'a [u8],
    key:&'a str,
    timeout:std::time::Duration,
    config:VectorConfig,
    worker:Option<&'a dyn crate::embedding::InstalledWorker>,
}

impl<'a> LocalEncoder<'a>{
    pub fn open(root:&'a Path,manifest:&'a [u8],key:&'a str,timeout:std::time::Duration,cfg:&VectorConfig)->Result<Self>{
        let installation=crate::embedding::preflight(root,manifest,key)?;
        if cfg.model!=format!("{}@{}",installation.model,installation.weights.sha256)
            || cfg.dimensions!=installation.dimensions
            || cfg.tokenizer!=installation.tokenizer.sha256
            || timeout.is_zero(){
            return Err("model identity differs from vector generation".into());
        }
        Ok(Self{root,manifest,key,timeout,config:cfg.clone(),worker:None})
    }
    /// Supply the native launcher's pre-authorized worker for this exact
    /// installation. Failure never falls through to another transport.
    pub fn with_worker(mut self,worker:&'a dyn crate::embedding::InstalledWorker)->Result<Self>{
        if !worker.authorized(self.root,self.key){return Err("model permission denied".into())}
        self.worker=Some(worker);
        Ok(self)
    }
    pub fn encode(&self,text:&str)->Result<Vec<f32>>{
        self.encode_guarded(text, || true)
    }
    pub fn encode_guarded(&self,text:&str,authorized:impl Fn()->bool)->Result<Vec<f32>>{
        Ok(crate::embedding::encode(self.root,self.manifest,self.key,text,self.timeout,&authorized,self.worker)?)
    }
    pub async fn build<'c>(&self,catalog:&Catalog,corpus:&'c Corpus)->Result<Vector<'c>>{
        self.build_guarded(catalog, corpus, || true).await
    }
    pub async fn build_guarded<'c>(&self,catalog:&Catalog,corpus:&'c Corpus,
        authorized:impl Fn()->bool)->Result<Vector<'c>>{
        Vector::build_guarded(catalog,corpus,&self.config,
            |chunk|self.encode_guarded(&chunk.text,&authorized),&authorized).await
    }
}

#[cfg(feature="text")]
use triai_core::search::{Error,Index,Mode,Request,TextConfig};

/// One host-owned session per authorized corpus and immutable index generation.
/// Open readers hold their catalogue leases until the session is dropped.
/// Replace the session on grant, release, manifest or configuration changes.
/// The host must also enforce its live grant when delivering subsequent pages.
#[cfg(feature="text")]
pub struct LocalSession<'a,A>{
    catalog:Catalog,
    corpus:&'a Corpus,
    text:TextConfig,
    vector:VectorConfig,
    authorization:String,
    authorized:A,
    fulltext:futures::lock::Mutex<Option<Arc<crate::text::Text<'a>>>>,
    semantic:futures::lock::Mutex<Option<Arc<Vector<'a>>>>,
}

#[cfg(feature="text")]
impl<'a,A:Fn()->bool> LocalSession<'a,A>{
    /// The caller supplies a filtered corpus and a live grant check bound to
    /// the same authorization. Construction does no I/O. Missing partitions
    /// are retried on later requests, so a late index can become available.
    pub fn new(catalog:&Catalog,corpus:&'a Corpus,text:&TextConfig,vector:&VectorConfig,
        authorization:&str,authorized:A)->Self{
        Self{
            catalog:catalog.clone(),corpus,text:text.clone(),vector:vector.clone(),
            authorization:authorization.into(),authorized,
            fulltext:futures::lock::Mutex::new(None),
            semantic:futures::lock::Mutex::new(None),
        }
    }

    fn check(&self,request:&Request<'_>)->std::result::Result<(),Error>{
        if request.authorization!=self.authorization || request.authorization.trim().is_empty()
            || !(self.authorized)(){
            return Err(Error::InvalidRequest);
        }
        Ok(())
    }

    pub async fn search(&self,request:&Request<'_>,encoder:Option<&LocalEncoder<'_>>)
        ->std::result::Result<crate::retrieve::Window<'a>,Error>{
        self.check(request)?;
        let corpus=self.corpus;
        // Serialize first open per channel, not query execution. No ranking,
        // encoded query, request fingerprint or result window is shared.
        let fulltext=if matches!(request.mode,Mode::Text|Mode::Hybrid){
            let mut reader=self.fulltext.lock().await;
            self.check(request)?;
            if reader.is_none(){
                let opened=crate::text::Text::open(&self.catalog,corpus,&self.text).ok();
                self.check(request)?;
                *reader=opened.map(Arc::new);
            }
            reader.clone()
        }else{None};
        let semantic=if matches!(request.mode,Mode::Vector|Mode::Hybrid)
            && encoder.is_some_and(|model|model.config==self.vector){
            let mut reader=self.semantic.lock().await;
            self.check(request)?;
            // Catalogue collection respects live leases. If a partition
            // disappeared outside that contract, don't advertise it as ready.
            if reader.as_ref().is_some_and(|index|{
                let path=index._lease.path();
                !path.symlink_metadata().is_ok_and(|m|m.is_dir())
                    || !path.join(".triai-manifest").symlink_metadata().is_ok_and(|m|m.is_file())
                    || !path.join(format!("{TABLE}.lance")).symlink_metadata().is_ok_and(|m|m.is_dir())
            }){
                *reader=None;
            }
            if reader.is_none(){
                let opened=Vector::open(&self.catalog,corpus,&self.vector).await.ok();
                self.check(request)?;
                *reader=opened.map(Arc::new);
            }
            reader.clone()
        }else{None};
        let ts=if fulltext.is_some(){Index::Ready(corpus.scope().clone(),self.text.clone())}else{Index::Missing};
        let vs=if semantic.is_some(){Index::Ready(corpus.scope().clone(),self.vector.clone())}else{Index::Missing};
        self.check(request)?;
        let result=crate::retrieve::retrieve_async(corpus,request,(&self.text,&ts),(&self.vector,&vs),|jobs|async move{
            let mut batches=Vec::new();
            for job in jobs{
                self.check(request)?;
                let batch=match &job.source{
                    Source::Text(_)=>fulltext.as_ref().ok_or(Error::IndexNotReady)?
                        .search_checked(&job,request.text,&self.authorized).map_err(|_|Error::WrongBatch)?.0,
                    Source::Vector(_)=>{
                        let model=encoder.ok_or(Error::IndexNotReady)?;
                        let values=model.encode(request.text).map_err(|_|Error::WrongBatch)?;
                        self.check(request)?;
                        semantic.as_ref().ok_or(Error::IndexNotReady)?
                            .search(&job,&values,corpus.chunks().len()).await.map_err(|_|Error::WrongBatch)?.0
                    }
                    Source::Exact=>return Err(Error::WrongBatch),
                };
                batches.push(batch);
            }
            Ok(batches)
        }).await;
        self.check(request)?;
        result
    }
}

/// One-shot compatibility path for a caller that already authorized the
/// request. Keep a LocalSession instead when serving multiple queries.
#[cfg(feature="text")]
pub async fn local<'a>(
    catalog:&Catalog,corpus:&'a Corpus,request:&Request<'_>,
    text:&TextConfig,vector:&VectorConfig,encoder:Option<&LocalEncoder<'_>>,
)->std::result::Result<crate::retrieve::Window<'a>,Error>{
    LocalSession::new(catalog,corpus,text,vector,request.authorization,||true)
        .search(request,encoder).await
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::chunks::{Kind, Span};
    use sha2::{Digest, Sha256};
    use triai_core::{package::{ObjectId, Package}, search::Scope};

    // Use the public corpus builder across the workspace boundary, including
    // its real content digests, release-specific fragment IDs and byte ranges.
    fn fixture(release: &str, raw: &str, limit: usize) -> Corpus {
        let (first, _) = raw.split_once('|').unwrap();
        let mut package = Package::parse(br#"{"schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,10],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        package.release = release.into();
        let object = ObjectId::Name("input".into());
        package.objects.push((object.clone(), raw.as_bytes().to_vec()));
        let scope = Scope {
            workspace: "w".into(),
            release: release.into(),
            rules: "r".into(),
            build: "b".into(),
            manifest: format!("{:x}", Sha256::digest(raw.as_bytes())),
        };
        let spans = [(10, 0, first.len()), (2, first.len() + 1, raw.len())]
            .map(|(entity, lo, hi)| Span {
                entity: Nat::from(entity),
                kind: Kind::Document,
                object: object.clone(),
                lo,
                hi,
            });
        Corpus::build(&scope, &package, "v1", limit, spans).unwrap()
    }

    #[tokio::test]
    async fn same_metric_as_an_exact_two_point_cosine_reference()->Result<()>{
        let root=tempfile::tempdir()?;
        let catalog=Catalog::open(root.path())?;
        let c=fixture("a","alpha|beta",16);
        let cfg=VectorConfig{model:"test".into(),chunker:c.chunker().into(),dimensions:2,
            tokenizer:"tok".into(),distance:"cosine".into(),generation:"g".into()};
        let job=Job{scope:c.scope().clone(),request:"query".into(),source:Source::Vector(cfg.clone())};
        let table=Vector::build(&catalog,&c,&cfg,|chunk|{
            Ok(if chunk.text=="alpha"{vec![1.,0.]}else{vec![0.,1.]})
        }).await?;
        drop(table);
        let table=Vector::open(&catalog,&c,&cfg).await?;
        let (batch,hits)=table.search(&job,&[1.,0.],2).await?;
        assert_eq!(batch.ranked,vec![(10.into(),0.),(2.into(),1.)]);
        assert_eq!(hits.len(),2);
        assert!(table.search(&job,&[1.],1).await.is_err());
        for changed in [
            VectorConfig{model:"new".into(),..cfg.clone()},
            VectorConfig{tokenizer:"new".into(),..cfg.clone()},
            VectorConfig{generation:"next".into(),..cfg.clone()},
            VectorConfig{chunker:"other".into(),..cfg.clone()},
            VectorConfig{dimensions:3,..cfg.clone()},
            VectorConfig{distance:"l2".into(),..cfg.clone()},
        ]{assert!(Vector::open(&catalog,&c,&changed).await.is_err());}
        let path=table._lease.path().to_owned();
        drop(table);
        std::fs::remove_dir_all(path)?;
        assert!(Vector::open(&catalog,&c,&cfg).await.is_err());
        Ok(())
    }

    fn config(corpus: &Corpus) -> VectorConfig {
        VectorConfig {
            model: "fixture@1".into(),
            chunker: corpus.chunker().into(),
            dimensions: 3,
            tokenizer: "tok".into(),
            distance: "cosine".into(),
            generation: "g".into(),
        }
    }

    fn query(corpus: &Corpus, cfg: &VectorConfig) -> Job {
        Job {
            scope: corpus.scope().clone(),
            source: Source::Vector(cfg.clone()),
            request: "query".into(),
        }
    }

    fn sample(chunk: &Chunk) -> [f32; 3] {
        match chunk.text.as_str() {
            "east" => [4., 0., 0.],
            "west" => [-2., 0., 0.],
            "near" => [6., 4., 2.],
            "side" => [0., 1., -2.],
            _ => panic!("unexpected fragment"),
        }
    }

    // Compare Lance's Float32 results against an independent Float64 exhaustive scan.
    fn cosine_distance(x: [f32; 3], y: [f32; 3]) -> f64 {
        let dot = |a: [f32; 3], b: [f32; 3]| {
            a.into_iter().zip(b).map(|(i, j)| f64::from(i) * f64::from(j)).sum::<f64>()
        };
        1. - dot(x, y) / (dot(x, x) * dot(y, y)).sqrt()
    }

    #[tokio::test]
    async fn reopened_lance_partition_matches_exact_cosine_and_preserves_raw_hits() -> Result<()> {
        let root = tempfile::tempdir()?;
        let c = fixture("a", "eastwest|nearside", 4);
        let cfg = config(&c);
        let job = query(&c, &cfg);
        {
            let catalog = Catalog::open(root.path())?;
            Vector::build(&catalog, &c, &cfg, |chunk| Ok(sample(chunk).to_vec())).await?;
        }
        let catalog = Catalog::open(root.path())?;
        let index = Vector::open(&catalog, &c, &cfg).await?;
        let schema = index.table.schema().await?;
        assert_eq!(schema.fields().len(), 3);
        for name in ["chunk", "entity"] {
            assert_eq!(schema.field_with_name(name)?.data_type(), &DataType::Utf8);
        }
        assert!(matches!(schema.field_with_name("vector")?.data_type(),
            DataType::FixedSizeList(item, 3) if item.data_type() == &DataType::Float32));
        let q = [3., 2., 1.];
        let mut reference: Vec<_> = c.chunks().iter()
            .map(|chunk| (chunk, cosine_distance(q, sample(chunk))))
            .collect();
        reference.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(reference.len(), 4);
        for limit in [1, 3, 8] {
            let (batch, hits) = index.search(&job, &q, limit).await?;
            assert_eq!(hits.len(), limit.min(reference.len()));
            assert_eq!(batch.coverage, if limit < 4 { Coverage::Partial } else { Coverage::Complete });
            let mut ranked = Vec::new();
            let mut seen = BTreeSet::new();
            for (hit, (chunk, expected)) in hits.iter().zip(&reference) {
                assert_eq!(hit.chunk, chunk.id);
                assert_eq!(hit.entity, chunk.span.entity);
                assert!((f64::from(hit.distance) - expected).abs() < 1e-5);
                if seen.insert(hit.entity.clone()) {
                    ranked.push((hit.entity.clone(), f64::from(hit.distance)));
                }
            }
            assert_eq!(batch.ranked, ranked);
        }
        Ok(())
    }

    #[tokio::test]
    async fn identical_content_in_two_releases_cannot_share_hits_or_missing_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let catalog = Catalog::open(root.path())?;
        let a = fixture("a", "east|west", 4);
        let b = fixture("b", "east|west", 4);
        let cfg = config(&a);
        let first = Vector::build(&catalog, &a, &cfg, |c| Ok(sample(c).to_vec())).await?;
        assert!(Vector::open(&catalog, &b, &cfg).await.is_err());
        let q = [1., 0., 0.];
        assert!(first.search(&query(&b, &cfg), &q, 1).await.is_err());
        let second = Vector::build(&catalog, &b, &cfg, |c| Ok(sample(c).to_vec())).await?;
        let (_, left) = first.search(&query(&a, &cfg), &q, 1).await?;
        let (_, right) = second.search(&query(&b, &cfg), &q, 1).await?;
        assert_ne!(left[0].chunk, right[0].chunk);
        let path = first._lease.path().to_owned();
        drop(first);
        std::fs::remove_dir_all(path.join("fragments.lance"))?;
        assert!(path.join(".triai-manifest").is_file());
        assert!(Vector::open(&catalog, &a, &cfg).await.is_err());
        Vector::open(&catalog, &b, &cfg).await?;
        Ok(())
    }

    #[tokio::test]
    async fn invalid_embedding_never_publishes_a_partial_generation() -> Result<()> {
        let root = tempfile::tempdir()?;
        let catalog = Catalog::open(root.path())?;
        let c = fixture("a", "east|west", 4);
        let cfg = config(&c);
        for invalid in [vec![0.; 3], vec![f32::NAN; 3], vec![f32::INFINITY; 3], vec![1.; 2]] {
            let result = Vector::build(&catalog, &c, &cfg, |chunk| {
                Ok(if chunk.text == "east" { invalid.clone() } else { sample(chunk).to_vec() })
            }).await;
            assert!(result.is_err());
            assert!(catalog.lease(&key(&c, &cfg)?)?.is_none());
        }
        let index = Vector::build(&catalog, &c, &cfg, |chunk| Ok(sample(chunk).to_vec())).await?;
        let job = query(&c, &cfg);
        assert!(index.search(&job, &[1., 0., 0.], 0).await.is_err());
        assert!(index.search(&job, &[0.; 3], 1).await.is_err());
        assert!(index.search(&job, &[f32::NAN; 3], 1).await.is_err());
        Ok(())
    }
}
