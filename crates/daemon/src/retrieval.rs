//! Release-bound search and range delivery. Connection-owned exports carry
//! their own state. The host checks the current grant for every dispatch.
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use triai_core::{
    honey::Honey,
    interpreter::{EvalError, Evaluator},
    package::{Nat, ObjectId, Package},
    plan::Plan,
    search::{self, Batch, Coverage, Index, Mode, Source, TextConfig, VectorConfig},
};

fn authorize(scope: &Scope<'_>, workspace: &str, permission: Permission) -> Result<(), Error> {
    if scope.workspace != workspace
        || workspace.is_empty()
        || !scope.permissions.contains(&permission)
    {
        return Err(Error::Forbidden);
    }
    Ok(())
}

pub struct Search<'a> {
    pub package: &'a Package,
    pub index: &'a search::Scope,
    pub text: (&'a TextConfig, &'a Index<TextConfig>),
    pub vector: (&'a VectorConfig, &'a Index<VectorConfig>),
    /// Labels supplied by the service's pinned metadata batch.
    pub labels: &'a BTreeMap<Nat, String>,
}
fn failure(error: search::Error) -> Error {
    match error {
        search::Error::IndexNotReady => Error::IndexNotReady,
        search::Error::InvalidRequest => Error::BadQuery,
        _ => Error::Internal,
    }
}

impl Search<'_> {
    pub fn run(
        &self,
        scope: &Scope<'_>,
        request: &search::Request<'_>,
        mut provider: impl FnMut(&search::Job) -> Result<Batch, Error>,
    ) -> Result<Value, Error> {
        authorize(scope, &self.index.workspace, Permission::Read)?;
        if self.index.release != self.package.release || self.index.rules != self.package.schema {
            return Err(Error::NoRelease);
        }
        let plan = request
            .plan(self.index, self.text, self.vector)
            .map_err(failure)?;
        let entities: BTreeMap<_, _> = self
            .package
            .dictionary
            .iter()
            .map(|(id, kind, _)| (id, kind))
            .collect();
        let mut batches = vec![];
        for job in plan.jobs() {
            if matches!(job.source, Source::Exact) {
                let ranked = self
                    .labels
                    .iter()
                    .filter(|(_, label)| *label == request.text)
                    .map(|(id, _)| (id.clone(), 1.0))
                    .collect();
                batches.push(Batch {
                    job: job.clone(),
                    coverage: if self
                        .package
                        .dictionary
                        .iter()
                        .all(|(id, _, _)| self.labels.contains_key(id))
                    {
                        Coverage::Complete
                    } else {
                        Coverage::Partial
                    },
                    ranked,
                });
            } else {
                batches.push(provider(job)?);
            }
        }
        let result = plan.merge(batches).map_err(failure)?;
        let mut items = vec![];
        for candidate in result.candidates.iter().take(request.limit as usize) {
            let kind = entities.get(&candidate.entity).ok_or(Error::BadSource)?;
            let label = self
                .labels
                .get(&candidate.entity)
                .filter(|s| !s.is_empty())
                .ok_or(Error::BadSource)?;
            let source = match candidate.contributions.as_slice() {
                [one] => match one.source {
                    Mode::Exact => "exact",
                    Mode::Text => "text",
                    Mode::Vector => "vector",
                    Mode::Hybrid => "hybrid",
                },
                _ => "hybrid",
            };
            items.push(json!({"entity":candidate.entity.to_string(),"label":label,"kind":kind,"source":source,"score":candidate.score}));
        }
        let coverage = match result.coverage {
            Coverage::Unknown => "unknown",
            Coverage::Complete if result.candidates.len() == items.len() => "complete",
            _ => "partial",
        };
        Ok(
            json!({"workspace":scope.workspace,"release":self.package.release,"items":items,"next_cursor":null,"coverage":coverage}),
        )
    }
}

/// Explicit object handles restrict which archived objects the peer can read.
/// Preserve original bytes even for an interval ending inside a UTF-8 codepoint.
pub fn source(
    scope: &Scope<'_>,
    package: &Package,
    handles: &BTreeMap<String, ObjectId>,
    input: LocalInput,
) -> Result<LocalOutput, Error> {
    let LocalInput::Source {
        workspace,
        release,
        object_id,
        offset,
        length,
    } = input
    else {
        return Err(Error::BadQuery);
    };
    authorize(scope, &workspace, Permission::Replay)?;
    if package.release != release {
        return Err(Error::NoRelease);
    }
    let object = handles.get(&object_id).ok_or(Error::Forbidden)?;
    let bytes = package
        .objects
        .iter()
        .find(|(id, _)| id == object)
        .ok_or(Error::BadSource)?;
    let parse = |s: String| {
        s.parse::<usize>()
            .ok()
            .filter(|n| n.to_string() == s)
            .ok_or(Error::BadQuery)
    };
    let start = parse(offset)?;
    let length = parse(length)?;
    if length > 1024 * 1024 {
        return Err(Error::BadQuery);
    }
    let end = start.checked_add(length).ok_or(Error::BadQuery)?;
    let slice = bytes.1.get(start..end).ok_or(Error::BadSource)?;
    Ok(LocalOutput::Source {
        release,
        chunk: STANDARD.encode(slice),
    })
}

pub struct Export {
    workspace: String,
    release: String,
    id: String,
    data: Vec<u8>,
    chunk: usize,
    position: usize,
    cursor: Option<String>,
    digest: String,
}
impl Export {
    pub fn new(scope: &Scope<'_>, id: String, honey: &Honey, chunk: usize) -> Result<Self, Error> {
        authorize(scope, scope.workspace, Permission::Replay)?;
        if id.is_empty() || !(1..=1024 * 1024).contains(&chunk) {
            return Err(Error::BadQuery);
        }
        let data = honey.encode().map_err(|_| Error::BadSource)?;
        let digest = format!("{:x}", Sha256::digest(&data));
        Ok(Self {
            workspace: scope.workspace.into(),
            release: honey.projection().release.clone(),
            id,
            data,
            chunk,
            position: 0,
            cursor: None,
            digest,
        })
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn page(
        &mut self,
        scope: &Scope<'_>,
        release: &str,
        id: &str,
        cursor: Option<&str>,
    ) -> Result<Value, Error> {
        if let Err(e) = authorize(scope, &self.workspace, Permission::Replay) {
            self.data.clear();
            return Err(e);
        }
        if self.release != release
            || self.id != id
            || cursor != self.cursor.as_deref()
            || self.position >= self.data.len()
        {
            return Err(Error::BadCursor);
        }
        let part = self.position / self.chunk;
        let end = (self.position + self.chunk).min(self.data.len());
        let body = STANDARD.encode(&self.data[self.position..end]);
        self.cursor = (end < self.data.len()).then(|| format!("{}-{end}", self.digest));
        self.position = end;
        Ok(
            json!({"workspace":self.workspace,"release":self.release,"rule_version":"triai/1",
            "result":{"view":"replay","honey_id":self.id,"bytes_base64":body,"part":part,"next_cursor":self.cursor}}),
        )
    }
}

/// The host resolves an opaque handle to a bound atom only inside its lease.
pub fn summary(
    scope: &Scope<'_>,
    p: &Package,
    id: &str,
    relation: &str,
    args: &[Nat],
    budget: usize,
) -> Result<Value, Error> {
    authorize(scope, scope.workspace, Permission::Read)?;
    if id.is_empty() || relation.len() != 3 || !("R01"..="R85").contains(&relation) {
        return Err(Error::BadQuery);
    }
    // A summary does not require raw archive access. Evaluate only the bound
    // predicate here. Build a replay projection after the host grants Replay.
    let plan = Plan::embedded().map_err(|_| Error::Internal)?;
    let evaluator =
        Evaluator::new(&plan, &p.ids, &p.rows, budget).map_err(|_| Error::InvalidBase)?;
    let member = evaluator.member(relation, args).map_err(|e| match e {
        EvalError::Budget => Error::Timeout,
        EvalError::InvalidBase => Error::InvalidBase,
        EvalError::InvalidRule => Error::BadQuery,
    })?;
    Ok(
        json!({"workspace":scope.workspace,"release":p.release,"rule_version":p.schema,
        "result":{"view":"summary","honey_id":id,"member":member,
        "relation":relation,"args":args.iter().map(ToString::to_string).collect::<Vec<_>>()}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use triai_core::honey;
    fn fixture() -> Package {
        Package::parse(include_bytes!("../../../fixtures/packages/minimal.json")).unwrap()
    }
    #[test]
    fn missing_vector_index_does_not_prevent_pinned_exact_lookup() {
        let mut p = fixture();
        p.dictionary.push((1.into(), "fn".into(), "key".into()));
        let scope = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Read]),
        };
        let index = search::Scope {
            workspace: "w".into(),
            release: "demo".into(),
            rules: "triai/1".into(),
            manifest: "a".into(),
            build: "b".into(),
        };
        let text = TextConfig {
            tokenizer: "a".into(),
            chunker: "b".into(),
            generation: "c".into(),
        };
        let vector = VectorConfig {
            model: "m".into(),
            tokenizer: "a".into(),
            chunker: "b".into(),
            generation: "c".into(),
            dimensions: 2,
            distance: "cosine".into(),
        };
        let labels = BTreeMap::from([(1.into(), "发送".into())]);
        let search = Search {
            package: &p,
            index: &index,
            text: (&text, &Index::Missing),
            vector: (&vector, &Index::Missing),
            labels: &labels,
        };
        let run = |mode| {
            search.run(
                &scope,
                &search::Request {
                    text: "发送",
                    mode,
                    authorization: "g",
                    window: "first",
                    limit: 5,
                },
                |_| panic!(),
            )
        };
        assert_eq!(run(Mode::Exact).unwrap()["items"][0]["entity"], "1");
        assert_eq!(run(Mode::Hybrid).unwrap()["coverage"], "partial");
        assert_eq!(run(Mode::Vector), Err(Error::IndexNotReady));
    }
    #[test]
    fn raw_bytes_cursors_and_revocation() {
        let allowed = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Replay, Permission::Read]),
        };
        let denied = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Read]),
        };
        let mut p = fixture();
        let object = ObjectId::Name("file".into());
        p.objects.push((object.clone(), "蜜".as_bytes().to_vec()));
        let handles = BTreeMap::from([("handle".into(), object)]);
        let input = || LocalInput::Source {
            workspace: "w".into(),
            release: "demo".into(),
            object_id: "handle".into(),
            offset: "1".into(),
            length: "2".into(),
        };
        let LocalOutput::Source { chunk, .. } = source(&allowed, &p, &handles, input()).unwrap()
        else {
            panic!()
        };
        assert_eq!(STANDARD.decode(chunk).unwrap(), &"蜜".as_bytes()[1..]);
        assert!(matches!(
            source(&denied, &p, &handles, input()),
            Err(Error::Forbidden)
        ));
        let args = [0.into(), 0.into(), 1.into()];
        assert_eq!(
            summary(&denied, &p, "h", "R01", &args, 10000).unwrap()["result"]["member"],
            false
        );
        let honey = honey::explain(&p, "R01", &args, 10000).unwrap();
        let mut export = Export::new(&allowed, "h".into(), &honey, 32).unwrap();
        let first = export.page(&allowed, "demo", "h", None).unwrap();
        let cursor = first["result"]["next_cursor"].as_str();
        assert_eq!(
            export.page(&allowed, "other", "h", cursor),
            Err(Error::BadCursor)
        );
        assert_eq!(
            export.page(&denied, "demo", "h", cursor),
            Err(Error::Forbidden)
        );
        assert_eq!(
            export.page(&allowed, "demo", "h", cursor),
            Err(Error::BadCursor)
        );
        let mut export = Export::new(&allowed, "h".into(), &honey, 32).unwrap();
        let mut cursor = None;
        let mut bytes = vec![];
        loop {
            let page = export
                .page(&allowed, "demo", "h", cursor.as_deref())
                .unwrap();
            bytes.extend(
                STANDARD
                    .decode(page["result"]["bytes_base64"].as_str().unwrap())
                    .unwrap(),
            );
            cursor = page["result"]["next_cursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), export.digest());
        assert!(!Honey::decode(&bytes).unwrap().replay(10000).unwrap());
    }
}
