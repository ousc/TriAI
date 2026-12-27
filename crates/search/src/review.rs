//! Immutable candidate records. Approval and denial come from a separately
//! authenticated human decision object, never from retrieval scores.
use crate::{chunks::Chunk, digest, retrieve::Window};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap,BTreeSet},
    fs,
    io::{self, Write},
    path::Path,
};
use triai_core::{
    package::Nat,
    search::{Coverage, Mode, Scope, Source},
};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Channel {
    Exact,
    Text {
        tokenizer: String,
        chunker: String,
        generation: String,
    },
    Vector {
        model: String,
        tokenizer: String,
        chunker: String,
        generation: String,
        dimensions: usize,
        distance: String,
    },
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Rank {
    pub channel: String,
    pub position: usize,
    pub score_bits: u64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Candidate {
    pub entity: Nat,
    pub fused_bits: u64,
    pub ranks: Vec<Rank>,
    pub excerpts: Vec<Chunk>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub task: Nat,
    pub workspace: String,
    pub release: String,
    pub rules: String,
    pub build: String,
    pub manifest: String,
    pub chunker: String,
    pub authorization: String,
    pub request: String,
    pub query: String,
    pub channels: Vec<Channel>,
    pub unavailable: Vec<String>,
    pub coverage: String,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub task: Nat,
    pub input_key: String,
    pub entity: Nat,
    pub denied: bool,
    pub original: Vec<u8>,
}

fn label(mode: Mode) -> String {
    match mode {
        Mode::Exact => "exact",
        Mode::Text => "text",
        Mode::Vector => "vector",
        Mode::Hybrid => "hybrid",
    }
    .into()
}

impl Input {
    pub fn freeze(task: Nat, window: &Window<'_>) -> Self {
        let s = window.corpus.scope();
        let result = window.result();
        let channels = result
            .jobs
            .iter()
            .map(|j| match &j.source {
                Source::Exact => Channel::Exact,
                Source::Text(t) => Channel::Text {
                    tokenizer: t.tokenizer.clone(),
                    chunker: t.chunker.clone(),
                    generation: t.generation.clone(),
                },
                Source::Vector(v) => Channel::Vector {
                    model: v.model.clone(),
                    tokenizer: v.tokenizer.clone(),
                    chunker: v.chunker.clone(),
                    generation: v.generation.clone(),
                    dimensions: v.dimensions,
                    distance: v.distance.clone(),
                },
            })
            .collect();
        let mut excerpts = BTreeMap::<Nat,Vec<Chunk>>::new();
        for candidate in &result.candidates {
            excerpts.insert(candidate.entity.clone(),Vec::new());
        }
        for piece in window.corpus.chunks() {
            if let Some(pieces)=excerpts.get_mut(&piece.span.entity){
                pieces.push(piece.clone());
            }
        }
        let candidates = result
            .candidates
            .iter()
            .map(|c| Candidate {
                entity: c.entity.clone(),
                fused_bits: c.score.to_bits(),
                ranks: c
                    .contributions
                    .iter()
                    .map(|r| Rank {
                        channel: label(r.source),
                        position: r.rank,
                        score_bits: r.raw_score.to_bits(),
                    })
                    .collect(),
                excerpts: excerpts.remove(&c.entity).unwrap_or_default(),
            })
            .collect();
        Self {
            task,
            workspace: s.workspace.clone(),
            release: s.release.clone(),
            rules: s.rules.clone(),
            build: s.build.clone(),
            manifest: s.manifest.clone(),
            chunker: window.corpus.chunker().into(),
            authorization: window.authorization.clone(),
            request: result.jobs[0].request.clone(),
            query: window.text.clone(),
            channels,
            candidates,
            unavailable: result.unavailable.iter().copied().map(label).collect(),
            coverage: match result.coverage {
                Coverage::Complete => "complete",
                Coverage::Partial => "partial",
                Coverage::Unknown => "unknown",
            }
            .into(),
        }
    }
    /// Store the exact bytes. The caller records this content key in the
    /// trusted task log, separately from the file and subsequent decision.
    pub fn write(&self, path: &Path) -> io::Result<String> {
        let bytes = serde_json::to_vec(self)?;
        write_new(path,&bytes)
    }
    pub fn replay(path: &Path, key: &str, authorization: &str) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        if digest(&bytes) != key {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let input: Self = serde_json::from_slice(&bytes)?;
        if input.authorization != authorization {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(input)
    }
    pub fn verify_decision(
        &self,
        decision: &Decision,
        authenticate: impl FnOnce(&Decision) -> bool,
    ) -> bool {
        self.task == decision.task
            && !decision.original.is_empty()
            && self.candidates.iter().any(|c| c.entity == decision.entity)
            && serde_json::to_vec(self).is_ok_and(|bytes| digest(&bytes) == decision.input_key)
            && authenticate(decision)
    }
}

fn write_new(path:&Path,bytes:&[u8])->io::Result<String>{
    let mut options=fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file=options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    fs::File::open(path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?.sync_all()?;
    Ok(digest(bytes))
}

/// Store this receipt in the trusted task ledger, separately from the objects.
/// Its task ID and content keys must never be supplied by a search client.
#[derive(Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub task:Nat,
    pub input_key:String,
    pub archive_key:String,
}

/// Only an authenticated review archive can bind a human's original bytes
/// to these fields. A candidate score or an agent-provided label cannot.
pub trait Authority {
    fn authentic(&self,input:&Input,decision:&Decision)->bool;
}

#[derive(Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub input:Input,
    pub decisions:Vec<Decision>,
}

impl Review {
    fn validate(&self,input_key:&str,authority:&dyn Authority)->io::Result<()>{
        let candidates:BTreeSet<_>=self.input.candidates.iter().map(|c|&c.entity).collect();
        let mut seen=BTreeSet::new();
        for d in &self.decisions {
            if d.task!=self.input.task || d.input_key!=input_key || d.original.is_empty()
                || !candidates.contains(&d.entity) || !seen.insert(&d.entity) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if !authority.authentic(&self.input,d){
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }

    /// Freeze the complete ranked window, including later pages and pending
    /// candidates. Any later human responses require a new immutable object.
    pub fn archive(
        path:&Path,task:Nat,window:&Window<'_>,decisions:Vec<Decision>,authority:&dyn Authority,
    )->io::Result<Receipt>{
        let review=Self{input:Input::freeze(task,window),decisions};
        review.persist(path,authority)
    }

    fn persist(&self,path:&Path,authority:&dyn Authority)->io::Result<Receipt>{
        let input_key=digest(&serde_json::to_vec(&self.input)?);
        self.validate(&input_key,authority)?;
        let raw=serde_json::to_vec(&("triai/search-review/1",self))?;
        let task=self.input.task.clone();
        Ok(Receipt{task,input_key,archive_key:write_new(path,&raw)?})
    }
}

impl Receipt {
    /// Recheck the caller's current grant and the archived decision bytes.
    /// No model, search provider, source checkout or live index participates.
    pub fn replay(
        &self,path:&Path,scope:&Scope,authorization:&str,authority:&dyn Authority,
    )->io::Result<Review>{
        let raw=fs::read(path)?;
        if digest(&raw)!=self.archive_key{return Err(io::ErrorKind::InvalidData.into())}
        let (version,review):(String,Review)=serde_json::from_slice(&raw)?;
        let input=&review.input;
        if version!="triai/search-review/1" || input.task!=self.task ||
            digest(&serde_json::to_vec(input)?)!=self.input_key {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if input.authorization!=authorization || input.workspace!=scope.workspace ||
            input.release!=scope.release || input.rules!=scope.rules || input.build!=scope.build ||
            input.manifest!=scope.manifest {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        review.validate(&self.input_key,authority)?;
        Ok(review)
    }

    /// Reopen the pending review from the trusted receipt before appending.
    /// No decision replaces an earlier verdict on the same candidate.
    pub fn append(
        &self,from:&Path,to:&Path,scope:&Scope,authorization:&str,
        decision:Decision,authority:&dyn Authority,
    )->io::Result<Receipt>{
        let mut review=self.replay(from,scope,authorization,authority)?;
        review.decisions.push(decision);
        review.persist(to,authority)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chunks::fixture, retrieve::retrieve};
    use triai_core::search::{Batch, Index, Request, TextConfig, VectorConfig};

    #[test]
    fn replay_needs_no_model_and_never_infers_a_human_vote() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("input");
        let key = {
            let corpus = fixture("v1", "旧引用|函数", 4);
            let t = TextConfig {
                tokenizer: "tok".into(),
                chunker: corpus.chunker().into(),
                generation: "1".into(),
            };
            let v = VectorConfig {
                model: "local-revision".into(),
                tokenizer: "tok".into(),
                chunker: corpus.chunker().into(),
                generation: "2".into(),
                dimensions: 2,
                distance: "cosine".into(),
            };
            let ready = Index::Ready(corpus.scope().clone(), v.clone());
            let request = Request {
                mode: Mode::Vector,
                authorization: "auth",
                text: "近义",
                window: "one",
                limit: 1,
            };
            let window = retrieve(
                &corpus,
                &request,
                (&t, &Index::Missing),
                (&v, &ready),
                |jobs| {
                    Ok(vec![Batch {
                        job: jobs[0].clone(),
                        coverage: Coverage::Partial,
                        ranked: vec![(10.into(), 0.015625), (2.into(), 0.125)],
                    }])
                },
            )
            .unwrap();
            Input::freeze(42.into(), &window).write(&path).unwrap()
        };
        assert!(Input::replay(&path, &key, "revoked").is_err());
        let input = Input::replay(&path, &key, "auth").unwrap();
        let first = &input.candidates[0];
        assert_eq!(first.entity, Nat::from(10));
        assert_eq!(first.ranks[0].score_bits, 0.015625f64.to_bits());
        assert_eq!(
            first
                .excerpts
                .iter()
                .map(|c| c.text.as_str())
                .collect::<String>(),
            "旧引用"
        );
        let archive = Decision {
            task: 42.into(),
            input_key: key.clone(),
            entity: 10.into(),
            denied: true,
            original: b"deny:10".to_vec(),
        };
        let original = serde_json::to_vec(&archive).unwrap();
        let mut decision: Decision = serde_json::from_slice(&original).unwrap();
        assert!(!input.verify_decision(&decision, |_| false));
        assert!(input.verify_decision(&decision, |d| d == &archive));
        decision.entity = 2.into();
        assert!(!input.verify_decision(&decision, |d| d == &archive));
        fs::write(&path, b"changed").unwrap();
        assert!(Input::replay(&path, &key, "auth").is_err());
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use crate::{chunks::fixture,retrieve::retrieve};
    use triai_core::search::{Batch,Index,Request,TextConfig,VectorConfig};

    struct Reviewer(bool);
    impl Authority for Reviewer {
        fn authentic(&self,input:&Input,d:&Decision)->bool{
            self.0 && input.task==Nat::from(45) && d.denied &&
                d.entity==Nat::from(2) && d.original==b"reviewer/7:deny:2"
        }
    }

    fn decision(receipt:&Receipt)->Decision{
        Decision{task:receipt.task.clone(),input_key:receipt.input_key.clone(),
            entity:2.into(),denied:true,original:b"reviewer/7:deny:2".to_vec()}
    }

    #[test]
    fn hybrid_decision_survives_index_removal_and_checks_the_entire_scope(){
        let root=tempfile::tempdir().unwrap();
        let first=root.path().join("pending");
        let second=root.path().join("reviewed");
        let (pending,scope,expected) = {
            let corpus=fixture("v7","api\r\n原始|api 新版",4);
            let t=TextConfig{tokenizer:"tok".into(),chunker:corpus.chunker().into(),generation:"g1".into()};
            let v=VectorConfig{model:"model/old".into(),tokenizer:"tok".into(),chunker:corpus.chunker().into(),
                generation:"g2".into(),dimensions:2,distance:"cosine".into()};
            let request=Request{mode:Mode::Hybrid,authorization:"grant/4",text:"api",window:"a",limit:1};
            let text=Index::Ready(corpus.scope().clone(),t.clone());
            let vector=Index::Ready(corpus.scope().clone(),v.clone());
            let window=retrieve(&corpus,&request,(&t,&text),(&v,&vector),|jobs|{
                assert_eq!(jobs.len(),2);
                Ok(vec![
                    Batch{job:jobs[1].clone(),coverage:Coverage::Partial,
                        ranked:vec![(2.into(),-0.0),(10.into(),0.8125)]},
                    Batch{job:jobs[0].clone(),coverage:Coverage::Complete,
                        ranked:vec![(10.into(),7.99),(2.into(),3.25)]},
                ])
            }).unwrap();
            assert_eq!(window.page("grant/4",0).unwrap().next,Some(1));
            let input=Input::freeze(45.into(),&window);
            let receipt=Review::archive(&first,45.into(),&window,vec![],&Reviewer(false)).unwrap();
            (receipt,corpus.scope().clone(),input)
        };
        let pending:Receipt=serde_json::from_slice(&serde_json::to_vec(&pending).unwrap()).unwrap();
        let original=pending.replay(&first,&scope,"grant/4",&Reviewer(false)).unwrap();
        assert_eq!(original.input,expected);
        assert!(original.decisions.is_empty());
        assert_eq!(expected.candidates.len(),2);
        assert_eq!(expected.candidates[0].entity,Nat::from(2));
        assert_eq!(expected.candidates[0].ranks.iter().map(|r|(r.channel.as_str(),r.position,r.score_bits)).collect::<Vec<_>>(),
            [("exact",1,1.0f64.to_bits()),("text",2,3.25f64.to_bits()),("vector",1,(-0.0f64).to_bits())]);
        assert_eq!(expected.candidates[1].excerpts.iter().map(|c|c.text.as_str()).collect::<String>(),"api\r\n原始");
        let approve=|d|pending.append(&first,&second,&scope,"grant/4",d,&Reviewer(true));
        let mut wrong=decision(&pending);
        wrong.input_key.push('x');
        assert!(approve(wrong).is_err());
        let mut forged=decision(&pending);
        forged.denied=false;
        assert!(approve(forged).is_err());
        assert!(!second.exists());
        let final_receipt=approve(decision(&pending)).unwrap();
        assert_eq!(final_receipt.input_key,pending.input_key);
        assert_ne!(final_receipt.archive_key,pending.archive_key);
        assert!(approve(decision(&pending)).is_err());
        let recovered=final_receipt.replay(&second,&scope,"grant/4",&Reviewer(true)).unwrap();
        assert_eq!(recovered.input,expected);
        assert_eq!(recovered.decisions,[decision(&pending)]);
        let mut foreign=scope.clone();
        foreign.release="v8".into();
        assert!(final_receipt.replay(&second,&foreign,"grant/4",&Reviewer(true)).is_err());
        assert!(final_receipt.replay(&second,&scope,"grant/5",&Reviewer(true)).is_err());
        assert!(final_receipt.replay(&second,&scope,"grant/4",&Reviewer(false)).is_err());
        let third=root.path().join("duplicate");
        assert!(final_receipt.append(&second,&third,&scope,"grant/4",decision(&pending),&Reviewer(true)).is_err());
        assert!(!third.exists());
        fs::write(&second,fs::read(&first).unwrap()).unwrap();
        assert!(final_receipt.replay(&second,&scope,"grant/4",&Reviewer(true)).is_err());
    }

    #[cfg(feature="text")]
    #[test]
    fn review_reopens_after_tantivy_generation_is_physically_removed(){
        use crate::{catalog::Catalog,text::{self,Text}};
        let root=tempfile::tempdir().unwrap();
        let index=root.path().join("index");
        let path=root.path().join("archive");
        let (receipt,scope,original)={
            let corpus=fixture("v1","hello|hello",64);
            let t=TextConfig{tokenizer:text::TOKENIZER.into(),chunker:corpus.chunker().into(),generation:"g1".into()};
            let v=VectorConfig{model:"disabled".into(),tokenizer:"v".into(),chunker:corpus.chunker().into(),
                generation:"g1".into(),dimensions:2,distance:"cosine".into()};
            let catalog=Catalog::open(&index).unwrap();
            drop(Text::build(&catalog,&corpus,&t).unwrap());
            let request=Request{text:"hello",authorization:"reader",mode:Mode::Text,window:"a",limit:1};
            let window=text::local(&catalog,&corpus,&request,&t,&v).unwrap();
            let expected=Input::freeze(45.into(),&window);
            assert_eq!(expected.candidates.len(),2);
            let receipt=Review::archive(&path,45.into(),&window,vec![],&Reviewer(false)).unwrap();
            (receipt,corpus.scope().clone(),expected)
        };
        fs::remove_dir_all(index).unwrap();
        let reviewed=root.path().join("approved");
        let receipt=receipt.append(&path,&reviewed,&scope,"reader",decision(&receipt),&Reviewer(true)).unwrap();
        let stored=receipt.replay(&reviewed,&scope,"reader",&Reviewer(true)).unwrap();
        assert_eq!(stored.input,original);
        assert_eq!(stored.decisions,[decision(&receipt)]);
    }
}
