//! Query the same immutable, host-approved projection as the syntax build.
//! Only identifiers leave this module. A static target is neither a proof of
//! R18 nor a recorded execution, and cannot issue a honey handle.
use super::{Arc, BTreeMap, Error, EvidenceVerifier, Mutex, Nat, Permission, RULES,
    ReadLease, Reply, Request, Running, Value, failure, json};
use std::{ops::Bound, sync::TryLockError};
use triai_analysis::workspace::{
    initial::{SourceIndex, source_semantics::Call},
    sync::Failure,
};

const CANDIDATES: usize = 32;
use triai_analysis::production::source_inventory::{Finding,approved_findings};

// Keep only the immutable projection from the package already authenticated
// at startup. Never share it with a branch, a later epoch or another pin.
pub(super) struct Documents {
    key: Key,
    rows: Arc<Vec<Finding>>,
}
impl Documents {
    pub(super) fn approved(package:&triai_core::package::Package,generation:u64,
        snapshot:&str,approved:&str)->Option<Self>{
        let rows=approved_findings(package).ok()?;
        Some(Self{key:Key{epoch:0,routed:false,release:package.release.clone(),
            generation,snapshot:snapshot.into(),approved:approved.into()},rows:Arc::new(rows)})
    }
}
type Calls = BTreeMap<Nat, Call>;

// The service owns one immutable policy and one workspace. Retain only the
// last projection, with neither a lease nor the spelling/bytes of a symbol.
#[derive(PartialEq, Eq)]
struct Key {
    epoch: u64,
    routed: bool,
    release: String,
    generation: u64,
    snapshot: String,
    approved: String,
}

#[derive(Default)]
pub(super) struct Cache(Mutex<Option<(Key, Arc<Calls>)>>);

fn matches(site: &Nat, call: &Call, id: &Nat) -> bool {
    site == id || &call.reference == id || call.owner.as_ref() == Some(id)
        || call.target.as_ref() == Some(id) || call.candidates.contains(id)
}

fn row(site: &Nat, call: &Call, filter: Option<&Nat>) -> Result<Value, Error> {
    let id = |value: &Nat| {
        let text = value.to_string();
        if text.len() > 128 { Err(Error::BadPackage) } else { Ok(text) }
    };
    let mut candidates = call.candidates.iter().take(CANDIDATES).collect::<Vec<_>>();
    let truncated = candidates.len() < call.candidates.len();
    // Do not hide the reason an entity-filtered row matched outside the prefix.
    if let Some(id) = filter.filter(|id| truncated && call.candidates.contains(*id)
        && !candidates.contains(id))
    {
        candidates[CANDIDATES - 1] = id;
    }
    Ok(json!({
        "site": id(site)?, "reference": id(&call.reference)?,
        "owner": call.owner.as_ref().map(id).transpose()?,
        "target": call.target.as_ref().map(id).transpose()?,
        "candidates": candidates.into_iter().map(id).collect::<Result<Vec<_>, _>>()?,
        "truncated": truncated,
    }))
}

impl<V: EvidenceVerifier + Send + Sync> Running<'_, V> {
    fn calls_for(&self, lease: &ReadLease, key: Key) -> Result<Arc<Calls>, Error> {
        let mut cache = self.host.source_calls.0.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => Error::Busy,
            TryLockError::Poisoned(_) => Error::Internal,
        })?;
        if let Some((_, calls)) = cache.as_ref().filter(|(stored, _)| stored == &key) {
            let calls = Arc::clone(calls);
            drop(cache);
            // A routed branch may be backed by a different physical catalog.
            // Verify its package before sharing the service's immutable view.
            if self.routed.is_some() {
                let package = self.read(lease).map_err(failure)?;
                if package.release != key.release || package.schema != RULES
                    || !self.allows_package(&package)
                {
                    return Err(Error::Forbidden);
                }
            }
            return Ok(calls);
        }
        let package = self.read(lease).map_err(failure)?;
        self.check()?;
        self.authorize()?;
        if package.release != key.release || package.schema != RULES {
            return Err(Error::NoRelease);
        }
        // from_approved streams the package through SHA-256 before deriving
        // any links. Never accept a projection or an expected digest on wire.
        let index = SourceIndex::from_approved(&package, &key.approved, &|| self.check().is_err());
        self.check()?;
        self.authorize()?;
        lease.revision(self.grant).map_err(failure)?;
        let index = index.map_err(|e| match e {
            Failure::Unauthorized => Error::Forbidden,
            Failure::Cancelled => Error::Cancelled,
            _ => Error::IndexNotReady,
        })?;
        if index.release != key.release || index.snapshot != key.snapshot {
            return Err(Error::StaleParent);
        }
        let calls = Arc::new(index.links.calls);
        *cache = Some((key, Arc::clone(&calls)));
        Ok(calls)
    }

    pub(super) fn source_page(&self, lease: &ReadLease, req: &Request, after: Option<&[Nat]>)
        -> Result<Reply, Error>
    {
        self.check()?;
        self.authorize()?;
        let rev = lease.revision(self.grant).map_err(failure)?;
        if self.scope.workspace != self.host.policy.workspace
            || !self.scope.permissions.contains(&Permission::Read)
            || req.args["workspace"] != self.scope.workspace || req.args["release"] != rev.id
            || rev.rules != RULES
        {
            return Err(Error::Forbidden);
        }
        let query = &req.args["request"];
        let filter = query.get("entity").map(|v| {
            let s = v.as_str().filter(|s| s.len() <= 128).ok_or(Error::BadQuery)?;
            serde_json::from_str::<Nat>(s).map_err(|_| Error::BadQuery)
        }).transpose()?;
        let limit = query["limit"].as_u64().unwrap_or(10);
        if !(1..=100).contains(&limit) { return Err(Error::BadQuery); }
        let lower = match after {
            None => Bound::Unbounded,
            Some([last]) => Bound::Excluded(last),
            _ => return Err(Error::BadCursor),
        };
        let key = Key {
            epoch: self.epoch, routed: self.routed.is_some(),
            release: rev.id.clone(), generation: rev.target.generation,
            snapshot: rev.target.fingerprint.clone(),
            approved: self.approved_digest(&rev.id).ok_or(Error::Forbidden)?.clone(),
        };
        if query["op"]=="document_relations" {
            let findings=if let Some(cache)=self.host.initial_documents.as_ref().filter(|d|d.key==key){
                Arc::clone(&cache.rows)
            } else {
                let p=self.read(lease).map_err(failure)?;
                if p.release!=rev.id || p.schema!=RULES || !self.allows_package(&p){return Err(Error::Forbidden)}
                Arc::new(approved_findings(&p).map_err(|_|Error::IndexNotReady)?)
            };
            let first=match after{None=>0,Some([last])=>last.to_string().parse::<usize>().map_err(|_|Error::BadCursor)?,_=>return Err(Error::BadCursor)};
            if first>findings.len(){return Err(Error::BadCursor)}
            let end=first.saturating_add(limit as usize).min(findings.len());
            let mut rows=Vec::new();
            for (offset,finding) in findings[first..end].iter().enumerate(){
                let mut row=json!(finding);
                row["site"]=json!((first+offset+1).to_string());
                rows.push(row);
            }
            self.authorize()?;
            self.check()?;
            lease.revision(self.grant).map_err(failure)?;
            return Ok(Reply::Wire{value:json!({"workspace":self.scope.workspace,"release":rev.id,
                "result":{"op":"document_relations","rows":rows,"next_cursor":null}}),
                next:(end<findings.len()).then(||vec![Nat::from(end as u64)]),issued:Vec::new()});
        }
        let calls = self.calls_for(lease,key)?;
        let mut rows = Vec::new();
        let mut next = None;
        let mut last = None;
        for (i, (site, call)) in calls.range::<Nat, _>((lower, Bound::Unbounded)).enumerate() {
            if i % 128 == 0 { self.check()?; }
            if filter.as_ref().is_some_and(|id| !matches(site, call, id)) { continue; }
            if rows.len() == limit as usize {
                next = Some(vec![last.ok_or(Error::Internal)?]);
                break;
            }
            rows.push(row(site, call, filter.as_ref())?);
            last = Some(site.clone());
        }
        self.authorize()?;
        self.check()?;
        lease.revision(self.grant).map_err(failure)?;
        Ok(Reply::Wire {
            value: json!({"workspace": self.scope.workspace, "release": rev.id,
                "result": {"op": "source_symbols", "rows": rows, "next_cursor": null}}),
            next, issued: Vec::new(),
        })
    }
}
