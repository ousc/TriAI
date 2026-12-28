//! One immutable Tantivy index per generation. The tokenizer input is
//! one ASCII term per Unicode scalar, including spaces and punctuation.
//! Original spelling and byte offsets stay in the pinned source corpus.
use crate::{catalog::{Catalog,Key,Lease},chunks::{Corpus,Kind,Span}};
use std::{borrow::Cow,collections::{BTreeMap,BTreeSet}};
use tantivy::{
    Index,IndexReader,TantivyDocument,Term,
    collector::TopDocs,
    query::{AllQuery,PhraseQuery,Query,TermQuery},
    schema::{Field,IndexRecordOption,Schema,STRING,STORED,TextFieldIndexing,TextOptions,Value},
    tokenizer::SimpleTokenizer,
};
use triai_core::{package::Nat,search::{Batch,Coverage,Job,Scope,Source,TextConfig}};

pub const TOKENIZER:&str="triai_scalar_v1";
pub type Result<T>=std::result::Result<T,Box<dyn std::error::Error+Send+Sync>>;

struct Fields {identity:Field,raw:Field,qualified:Field,body:Field,terms:Field}
fn fields()->(Schema,Fields){
    let mut schema=Schema::builder();
    let indexing=TextFieldIndexing::default().set_tokenizer(TOKENIZER)
        .set_index_option(IndexRecordOption::WithFreqsAndPositions);
    let fields=Fields{
        identity:schema.add_text_field("identity",STRING|STORED),
        raw:schema.add_text_field("raw",STRING|STORED),
        qualified:schema.add_text_field("qualified",STRING|STORED),
        body:schema.add_text_field("body",STORED),
        terms:schema.add_text_field("terms",TextOptions::default().set_indexing_options(indexing)),
    };
    (schema.build(),fields)
}
fn terms(text:&str)->impl Iterator<Item=String>+'_{
    text.chars().map(|c|format!("u{:x}",u32::from(c)))
}
struct Document{
    span:Span,
    text:String,
    chunks:Vec<(String,usize,usize)>,
}
fn documents(corpus:&Corpus)->BTreeMap<String,Document>{
    let mut groups=BTreeMap::new();
    for c in corpus.chunks(){
        let doc=groups.entry(&c.span).or_insert_with(||Document{
            span:c.span.clone(),text:String::new(),chunks:vec![],
        });
        doc.chunks.push((c.id.clone(),c.lo,c.hi));
        doc.text.push_str(&c.text);
    }
    groups.into_values().map(|d|(d.chunks[0].0.clone(),d)).collect()
}

#[derive(Debug)]
pub struct Hit{
    pub entity:Nat,
    pub lo:usize,
    pub hi:usize,
    pub chunks:Vec<String>,
    pub score:f32,
}

pub struct Text<'a>{
    scope:Cow<'a,Scope>,
    config:TextConfig,
    docs:BTreeMap<String,Document>,
    fields:Fields,
    reader:IndexReader,
    _lease:Option<Lease>,
}

fn key(corpus:&Corpus,config:&TextConfig)->Result<Key>{
    if config.chunker!=corpus.chunker()||config.tokenizer!=TOKENIZER||config.generation.trim().is_empty(){
        return Err("invalid text generation".into());
    }
    Ok(Key::new(corpus.scope(),&Source::Text(config.clone()))?)
}

impl Text<'static>{
    /// Private, process-local generation for hosts that cannot write an index
    /// directory. Only retain the approved document fragments, never the package.
    pub fn in_memory_checked(corpus:&Corpus,config:&TextConfig,authorized:impl Fn()->bool)->Result<Self>{
        if !authorized(){return Err("text access revoked".into())}
        key(corpus,config)?;
        let (schema,f)=fields();
        let index=Index::create_in_ram(schema);
        Self::populate(&index,f,corpus,&authorized)?;
        if !authorized(){return Err("text access revoked".into())}
        let reader=Self::verify(index,None,Cow::Owned(corpus.scope().clone()),corpus,config)?;
        if !authorized(){return Err("text access revoked".into())}
        Ok(reader)
    }
}

impl<'a> Text<'a>{
    pub fn build(catalog:&Catalog,corpus:&'a Corpus,config:&TextConfig)->Result<Self>{
        Self::build_checked(catalog,corpus,config,||true)
    }
    /// A host with revocable access checks the current grant while staging,
    /// before making an immutable generation visible and before delivery.
    pub fn build_checked(catalog:&Catalog,corpus:&'a Corpus,config:&TextConfig,
        authorized:impl Fn()->bool)->Result<Self>{
        if !authorized(){return Err("text access revoked".into())}
        let stage=catalog.begin(key(corpus,config)?)?;
        let (schema,f)=fields();
        Self::populate(&Index::create_in_dir(stage.path(),schema)?,f,corpus,&authorized)?;
        let manifest=stage.manifest()?;
        if !authorized(){return Err("text access revoked".into())}
        let lease=stage.commit(&manifest)?;
        let reader=Self::checked(lease,corpus,config)?;
        if !authorized(){return Err("text access revoked".into())}
        Ok(reader)
    }
    fn populate(index:&Index,f:Fields,corpus:&Corpus,authorized:&impl Fn()->bool)->Result<()>{
        index.tokenizers().register(TOKENIZER,SimpleTokenizer::default());
        let mut writer=index.writer_with_num_threads::<TantivyDocument>(1,20_000_000)?;
        for (id,d) in documents(corpus){
            if !authorized(){return Err("text access revoked".into())}
            let mut doc=TantivyDocument::default();
            doc.add_text(f.identity,id);
            doc.add_text(f.body,&d.text);
            match d.span.kind{
                Kind::Symbol=>doc.add_text(f.raw,&d.text),
                Kind::Qualified=>doc.add_text(f.qualified,&d.text),
                _=>{}
            }
            doc.add_text(f.terms,terms(&d.text).collect::<Vec<_>>().join(" "));
            writer.add_document(doc)?;
        }
        writer.commit()?;
        writer.wait_merging_threads()?;
        Ok(())
    }
    pub fn open(catalog:&Catalog,corpus:&'a Corpus,config:&TextConfig)->Result<Self>{
        let lease=catalog.lease(&key(corpus,config)?)?.ok_or("missing text generation")?;
        Self::checked(lease,corpus,config)
    }
    fn checked(lease:Lease,corpus:&'a Corpus,config:&TextConfig)->Result<Self>{
        let index=Index::open_in_dir(lease.path())?;
        Self::verify(index,Some(lease),Cow::Borrowed(corpus.scope()),corpus,config)
    }
    fn verify(index:Index,lease:Option<Lease>,scope:Cow<'a,Scope>,corpus:&Corpus,config:&TextConfig)->Result<Self>{
        let (schema,f)=fields();
        if index.schema()!=schema{return Err("text schema mismatch".into());}
        index.tokenizers().register(TOKENIZER,SimpleTokenizer::default());
        let reader=index.reader()?;
        let s=reader.searcher();
        let docs=documents(corpus);
        if s.num_docs()!=docs.len() as u64{return Err("incomplete text generation".into());}
        let mut seen=BTreeSet::new();
        for (_,address) in s.search(&AllQuery,&TopDocs::with_limit(docs.len().max(1)))?{
            let doc=s.doc::<TantivyDocument>(address)?;
            let id=doc.get_first(f.identity).and_then(|v|v.as_str()).ok_or("missing chunk identity")?;
            let expected=docs.get(id).ok_or("unknown chunk identity")?;
            if !seen.insert(id.to_owned())||doc.get_first(f.body).and_then(|v|v.as_str())!=Some(expected.text.as_str()){
                return Err("text content mismatch".into());
            }
            for (field,kind) in [(f.raw,Kind::Symbol),(f.qualified,Kind::Qualified)]{
                let stored=doc.get_first(field).and_then(|v|v.as_str());
                if stored!=(expected.span.kind==kind).then_some(expected.text.as_str()){
                    return Err("text identity mismatch".into())
                }
            }
        }
        if seen.len()!=docs.len(){return Err("missing text documents".into());}
        Ok(Self{scope,config:config.clone(),docs,fields:f,reader,_lease:lease})
    }
    pub fn search(&self,job:&Job,text:&str)->Result<(Batch,Vec<Hit>)>{
        self.search_checked(job,text,||true)
    }
    pub fn search_checked(&self,job:&Job,text:&str,authorized:impl Fn()->bool)->Result<(Batch,Vec<Hit>)>{
        if !authorized(){return Err("text access revoked".into())}
        if job.scope!=*self.scope || job.source!=Source::Text(self.config.clone())||text.is_empty(){
            return Err("wrong text job".into());
        }
        let terms:Vec<_>=terms(text).map(|s|Term::from_field_text(self.fields.terms,&s)).collect();
        let query:Box<dyn Query>=if terms.len()==1{
            Box::new(TermQuery::new(terms[0].clone(),IndexRecordOption::WithFreqs))
        }else{Box::new(PhraseQuery::new(terms))};
        let s=self.reader.searcher();
        let mut hits=vec![];
        let mut best=BTreeMap::<Nat,f64>::new();
        for (score,address) in s.search(&*query,&TopDocs::with_limit(self.docs.len().max(1)))?{
            let doc=s.doc::<TantivyDocument>(address)?;
            let id=doc.get_first(self.fields.identity).and_then(|v|v.as_str()).ok_or("missing identity")?;
            let d=self.docs.get(id).ok_or("unrecognized identity")?;
            let offset=d.text.find(text).ok_or("position mismatch")?;
            let lo=d.span.lo+offset;
            let hi=lo+text.len();
            let chunks=d.chunks.iter().filter(|(_,start,end)|*start<hi&&lo<*end)
                .map(|(id,_,_)|id.clone()).collect();
            hits.push(Hit{entity:d.span.entity.clone(),lo,hi,chunks,score});
            best.entry(d.span.entity.clone()).and_modify(|v|*v=v.max(f64::from(score))).or_insert(f64::from(score));
        }
        let mut ranked:Vec<_>=best.into_iter().collect();
        ranked.sort_by(|a,b|b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        if !authorized(){return Err("text access revoked".into())}
        Ok((Batch{job:job.clone(),coverage:Coverage::Complete,ranked},hits))
    }
}

/// Local dispatch when no embedding worker is available. An absent or
/// unverified generation is unavailable before planning. An interrupted
/// worker after planning fails the request instead of supplying no matches.
pub fn local<'a>(
    catalog:&Catalog,corpus:&'a Corpus,request:&triai_core::search::Request<'_>,
    config:&TextConfig,vector:&triai_core::search::VectorConfig,
)->std::result::Result<crate::retrieve::Window<'a>,triai_core::search::Error>{
    use triai_core::search::{Error,Index as Availability,Mode};
    let text=match request.mode{
        Mode::Text|Mode::Hybrid=>Text::open(catalog,corpus,config).ok(),
        _=>None,
    };
    let state=match text{
        Some(_)=>Availability::Ready(corpus.scope().clone(),config.clone()),
        None=>Availability::Missing,
    };
    crate::retrieve::retrieve(corpus,request,(config,&state),(vector,&Availability::Missing),|jobs|{
        let index=text.as_ref().ok_or(Error::IndexNotReady)?;
        jobs.iter().map(|job|index.search(job,request.text).map(|(batch,_)|batch).map_err(|_|Error::WrongBatch)).collect()
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::chunks::fixture;
    #[test]
    fn revoked_staging_never_opens_and_a_live_reader_rechecks_delivery()->Result<()>{
        use std::cell::Cell;
        let dir=tempfile::tempdir()?;
        let catalog=Catalog::open(dir.path())?;
        let corpus=fixture("one","请求调度",5);
        let config=TextConfig{tokenizer:TOKENIZER.into(),chunker:corpus.chunker().into(),generation:"one".into()};
        // Entry and staging one document are allowed. Withdraw consent
        // after the writer flushes, before making the generation visible.
        let checks=Cell::new(0);
        assert!(Text::build_checked(&catalog,&corpus,&config,||{
            checks.set(checks.get()+1);
            checks.get()<3
        }).is_err());
        assert_eq!(checks.get(),3);
        assert!(catalog.lease(&key(&corpus,&config)?)?.is_none());
        let reader=Text::build_checked(&catalog,&corpus,&config,||true)?;
        let job=Job{scope:corpus.scope().clone(),source:Source::Text(config),request:"one".into()};
        let permit=Cell::new(true);
        assert!(reader.search_checked(&job,"请求",||permit.replace(false)).is_err());
        assert!(reader.search_checked(&job,"请求",||false).is_err());
        assert_eq!(reader.search_checked(&job,"请求",||true)?.1.len(),1);
        Ok(())
    }

    #[test]
    fn reopened_identifiers_and_qualified_names_keep_source_offsets()->Result<()>{
        use triai_core::package::{ObjectId,Package};
        let mut package=Package::parse(br#"{"schema":"triai/1","release":"a","parent":null,"ids":[0,1,2,3,4,10,11,12],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        let raw="前言|Send|send|Queue::Send|其他";
        let object=ObjectId::Name("blob".into());
        package.objects.push((object.clone(),raw.as_bytes().to_vec()));
        let spans=[(10,Kind::Symbol,"Send"),(11,Kind::Symbol,"send"),(12,Kind::Qualified,"Queue::Send")]
            .map(|(id,kind,token)|{
                let lo=raw.find(token).unwrap();
                Span{entity:Nat::from(id),kind,object:object.clone(),lo,hi:lo+token.len()}
            });
        let scope=fixture("a",raw,5).scope().clone();
        let corpus=Corpus::build(&scope,&package,"v1",5,spans).unwrap();
        let config=TextConfig{tokenizer:TOKENIZER.into(),chunker:corpus.chunker().into(),generation:"qualified".into()};
        let dir=tempfile::tempdir()?;
        drop(Text::build(&Catalog::open(dir.path())?,&corpus,&config)?);
        let catalog=Catalog::open(dir.path())?;
        let reader=Text::open(&catalog,&corpus,&config)?;
        let job=Job{scope,source:Source::Text(config),request:"test".into()};
        for (term,ids) in [("Send",vec![10,12]),("send",vec![11]),("Queue::Send",vec![12])]{
            let (_,hits)=reader.search(&job,term)?;
            assert_eq!(hits.iter().map(|h|h.entity.clone()).collect::<BTreeSet<_>>(),
                ids.into_iter().map(Nat::from).collect::<BTreeSet<_>>());
            for hit in hits{
                assert_eq!(&raw[hit.lo..hit.hi],term);
                if term=="Queue::Send"{assert!(hit.chunks.len()>1)}
            }
        }
        assert!(reader.search(&job,"前言")?.1.is_empty());
        Ok(())
    }
    #[test]
    fn phrases_cross_chunks_and_new_releases_exclude_deleted_terms()->Result<()>{
        let dir=tempfile::tempdir()?;
        let catalog=Catalog::open(dir.path())?;
        let a=fixture("a","A::Send 请求调度|a::send",5);
        let b=fixture("b","a::send",5);
        let t=TextConfig{tokenizer:TOKENIZER.into(),chunker:a.chunker().into(),generation:"g".into()};
        let job=|c:&Corpus|Job{scope:c.scope().clone(),source:Source::Text(t.clone()),request:"r".into()};
        drop(Text::build(&catalog,&a,&t)?);
        let old=Text::open(&catalog,&a,&t)?;
        let new=Text::build(&catalog,&b,&t)?;
        let (_,hits)=old.search(&job(&a),"请求调度")?;
        assert_eq!(hits.len(),1);
        assert!(hits[0].chunks.len()>1);
        assert_eq!(&"A::Send 请求调度"[hits[0].lo..hits[0].hi],"请求调度");
        assert_eq!(old.search(&job(&a),"A::Send")?.0.ranked[0].0,Nat::from(10));
        assert_eq!(old.search(&job(&a),"a::send")?.0.ranked[0].0,Nat::from(2));
        assert!(new.search(&job(&b),"请求")?.1.is_empty());
        assert!(new.search(&job(&a),"a").is_err());
        let bad=TextConfig{tokenizer:"other".into(),..t.clone()};
        assert!(Text::open(&catalog,&a,&bad).is_err());
        Ok(())
    }
}
