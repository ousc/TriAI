//! Resolve one complete, authorized window. All pages borrow the same frozen
//! ranking; worker completion order and later index generations cannot change it.
use crate::chunks::Corpus;
use std::collections::{BTreeMap, BTreeSet};
use triai_core::{
    package::Nat,
    search::{
        Batch, Candidate, Coverage, Error, Index, Job, Plan, Request, ResultSet, Source, TextConfig,
        VectorConfig,
    },
};

pub struct Window<'a> {
    pub(crate) corpus: &'a Corpus,
    pub(crate) text: String,
    pub(crate) authorization: String,
    pub(crate) result: ResultSet,
    limit: usize,
}
pub struct Page<'a> {
    pub items: &'a [Candidate],
    pub next: Option<usize>,
}
impl Window<'_> {
    pub fn result(&self) -> &ResultSet {
        &self.result
    }
    /// The service keeps the window and its numeric offset behind the
    /// authenticated cursor. Do not send an offset as a client capability.
    pub fn page(&self, authorization: &str, offset: usize) -> Result<Page<'_>, Error> {
        let items = &self.result.candidates;
        if authorization != self.authorization
            || offset > items.len()
            || (offset != 0 && offset % self.limit != 0)
        {
            return Err(Error::InvalidRequest);
        }
        let end = offset.saturating_add(self.limit).min(items.len());
        Ok(Page {
            items: &items[offset..end],
            next: (end < items.len()).then_some(end),
        })
    }
}

fn exact(job: Job, corpus: &Corpus, query: &str) -> Batch {
    // Reassemble each authorized source independently. A hit may straddle
    // chunk boundaries, never two distinct excerpts.
    let mut texts = BTreeMap::new();
    for chunk in corpus.chunks() {
        texts
            .entry(&chunk.span)
            .or_insert_with(String::new)
            .push_str(&chunk.text);
    }
    let mut scores: BTreeMap<Nat, usize> = BTreeMap::new();
    for (span, text) in texts {
        let count = text.matches(query).count();
        if count > 0 {
            *scores.entry(span.entity.clone()).or_default() += count;
        }
    }
    let mut ranked: Vec<_> = scores
        .into_iter()
        .map(|(id, count)| (id, count as f64))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Batch {
        job,
        coverage: Coverage::Complete,
        ranked,
    }
}

/// Only pass a corpus filtered by the host's current authorization.
/// The worker must reply exactly once per job, even for empty results.
pub fn retrieve<'a>(
    corpus: &'a Corpus,
    request: &Request<'_>,
    text: (&TextConfig, &Index<TextConfig>),
    vector: (&VectorConfig, &Index<VectorConfig>),
    dispatch: impl FnOnce(&[Job]) -> Result<Vec<Batch>, Error>,
) -> Result<Window<'a>, Error> {
    let (plan,jobs,batches)=prepare(corpus,request,text,vector)?;
    let replies=if jobs.is_empty(){vec![]}else{dispatch(&jobs)?};
    finish(corpus,request,plan,batches,replies)
}

/// Same window and rank semantics for asynchronous database and model jobs.
pub async fn retrieve_async<'a,F>(
    corpus:&'a Corpus,
    request:&Request<'_>,
    text:(&TextConfig,&Index<TextConfig>),
    vector:(&VectorConfig,&Index<VectorConfig>),
    dispatch:impl FnOnce(Vec<Job>)->F,
)->Result<Window<'a>,Error>
where F:std::future::Future<Output=Result<Vec<Batch>,Error>>{
    let (plan,jobs,batches)=prepare(corpus,request,text,vector)?;
    let replies=if jobs.is_empty(){vec![]}else{dispatch(jobs).await?};
    finish(corpus,request,plan,batches,replies)
}

fn prepare(
    corpus:&Corpus,
    request:&Request<'_>,
    text:(&TextConfig,&Index<TextConfig>),
    vector:(&VectorConfig,&Index<VectorConfig>),
)->Result<(Plan,Vec<Job>,Vec<Batch>),Error>{
    let text_state = if text.0.chunker == corpus.chunker() {
        text.1
    } else {
        &Index::Missing
    };
    let vector_state = if vector.0.chunker == corpus.chunker() {
        vector.1
    } else {
        &Index::Missing
    };
    let plan = request.plan(
        corpus.scope(),
        (text.0, text_state),
        (vector.0, vector_state),
    )?;
    let mut jobs = Vec::new();
    let mut batches = Vec::new();
    for job in plan.jobs() {
        if job.source == Source::Exact {
            batches.push(exact(job.clone(), corpus, request.text));
        } else {
            jobs.push(job.clone());
        }
    }
    Ok((plan,jobs,batches))
}

fn finish<'a>(
    corpus:&'a Corpus,request:&Request<'_>,plan:Plan,mut batches:Vec<Batch>,replies:Vec<Batch>,
)->Result<Window<'a>,Error>{
    batches.extend(replies);
    let allowed: BTreeSet<_> = corpus.chunks().iter().map(|c| &c.span.entity).collect();
    if batches
        .iter()
        .any(|b| b.ranked.iter().any(|(id, _)| !allowed.contains(id)))
    {
        return Err(Error::InvalidHit);
    }
    Ok(Window {
        corpus,
        text: request.text.into(),
        authorization: request.authorization.into(),
        result: plan.merge(batches)?,
        limit: usize::from(request.limit),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::fixture;
    use triai_core::search::Mode;
    #[test]
    fn full_window_is_fused_before_pagination_and_missing_replies_fail() {
        let corpus = fixture("a", "甲乙丙|甲乙丙", 4);
        let t = TextConfig {
            chunker: corpus.chunker().into(),
            tokenizer: "tok".into(),
            generation: "1".into(),
        };
        let v = VectorConfig {
            chunker: corpus.chunker().into(),
            tokenizer: "tok".into(),
            generation: "1".into(),
            model: "m".into(),
            dimensions: 2,
            distance: "cosine".into(),
        };
        let req = Request {
            text: "乙丙",
            authorization: "grant",
            window: "request",
            mode: Mode::Hybrid,
            limit: 1,
        };
        let fallback = retrieve(
            &corpus,
            &req,
            (&t, &Index::Missing),
            (&v, &Index::Building),
            |_| panic!(),
        )
        .unwrap();
        assert_eq!(fallback.result().unavailable, [Mode::Text, Mode::Vector]);
        assert_eq!(fallback.result().coverage, Coverage::Partial);
        let first = fallback.page("grant", 0).unwrap();
        assert_eq!(first.items[0].entity, Nat::from(2));
        let second = fallback.page("grant", first.next.unwrap()).unwrap();
        assert_eq!(second.items[0].entity, Nat::from(10));
        assert_eq!(second.next, None);
        assert!(fallback.page("other", 0).is_err());
        let ready_t = Index::Ready(corpus.scope().clone(), t.clone());
        let ready_v = Index::Ready(corpus.scope().clone(), v.clone());
        let run = |reverse: bool| {
            retrieve(&corpus, &req, (&t, &ready_t), (&v, &ready_v), |jobs| {
                let mut batches: Vec<_> = jobs
                    .iter()
                    .map(|job| Batch {
                        job: job.clone(),
                        coverage: Coverage::Complete,
                        ranked: if matches!(job.source, Source::Text(_)) {
                            vec![(2.into(), 6.0)]
                        } else {
                            vec![(10.into(), 0.4)]
                        },
                    })
                    .collect();
                if reverse {
                    batches.reverse();
                }
                Ok(batches)
            })
            .unwrap()
        };
        assert_eq!(run(false).result(), run(true).result());
        for (replies, expected) in [
            (vec![], Error::WrongBatch),
            (vec![(4.into(), 1.0)], Error::InvalidHit),
        ] {
            let result = retrieve(
                &corpus,
                &req,
                (&t, &ready_t),
                (&v, &Index::Missing),
                |jobs| {
                    if replies.is_empty() {
                        Ok(vec![])
                    } else {
                        Ok(vec![Batch {
                            job: jobs[0].clone(),
                            coverage: Coverage::Complete,
                            ranked: replies,
                        }])
                    }
                },
            );
            assert!(matches!(result,Err(e) if e==expected));
        }
    }
}
