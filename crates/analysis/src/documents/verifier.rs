//! Replay the trusted review ledger before opening a catalog. The caller
//! supplies grants, frozen tasks and decisions from its authenticated archive,
//! never from a request or the candidate package itself.
use super::{ReviewInput, approvals::{self,Authority,archived}, candidates::Scope};
use sha2::{Digest,Sha256};
use std::collections::{BTreeMap,BTreeSet};
use triai_core::package::{Approval,Error,EvidenceVerifier,History,Nat,ObjectId,Package,Source};

#[derive(Clone)]
pub struct Certificate {
    pub issued_in:String,
    pub scope:Scope,
    pub tasks:BTreeSet<Nat>,
    pub producer:String,
    pub issuer:String,
    pub object:ObjectId,
}

#[derive(Clone,Default)]
pub struct Ledger {
    pub reviews:Vec<ReviewInput>,
    pub certificates:Vec<Certificate>,
}

/// An immutable authorization snapshot for one workspace. Rebuild it on
/// revocation. The supplied source verifier must bind the workspace and the
/// exact approved package. Review authority is checked independently.
pub struct Reviewed<V> {
    sources:V,
    approved:BTreeMap<String,[u8;32]>,
    inventories:BTreeMap<String,Ledger>,
}

fn digest(p:&Package)->Result<[u8;32],Error>{
    let raw=serde_json::to_vec(p).map_err(|_|Error::BadPackage)?;
    Ok(Sha256::digest(raw).into())
}

fn state(name:&str)->bool{
    matches!(name,"published"|"rejected")
}

fn check(
    p:&Package, parent:Option<&Package>, ledger:&Ledger, host:&dyn Authority,
    issued:&mut BTreeSet<(String,ObjectId)>
)->Result<(),Error>{
    ledger.check_inventory(p)?;
    let mut entries:Vec<_>=ledger.reviews.iter().map(|r|&r.approval).collect();
    entries.sort();
    let mut actual:Vec<_>=p.approvals.iter().collect();
    actual.sort();
    if actual!=entries{return Err(Error::BadSource)}
    // Strip the conclusions before reconstructing them. The authority sees
    // the original package, including its exact signed content.
    let mut base=p.clone();
    base.rows.retain(|r|!state(&r.0));
    base.sources.retain(|s|!state(&s.0.0));
    let bound=Bound{package:p,host};
    let mut expected=approvals::project(&base,parent,&ledger.reviews,&bound)?;
    let mut observed:Vec<_>=p.sources.iter().filter(|s|state(&s.0.0)||s.0.0=="completeCandidates").cloned().collect();
    base.rows.retain(|r|!matches!(r.0.as_str(),"candidateAt"|"completeCandidates"));
    base.sources.retain(|s|!matches!(s.0.0.as_str(),"candidateAt"|"completeCandidates"));
    let mut scopes=BTreeSet::new();
    for cert in &ledger.certificates {
        let scope=&cert.scope;
        let group=[scope.snapshot.clone(),scope.fragment.clone(),scope.claim.clone()];
        let key=(cert.issued_in.clone(),cert.object.clone());
        if !scopes.insert(group.clone()) || (cert.issued_in!=p.release && !issued.contains(&key)) {
            return Err(Error::BadSource);
        }
        // Preserve a historical certificate only when every input, status,
        // producer and candidate still reproduces its original manifest.
        base.release.clone_from(&cert.issued_in);
        let manifest=scope.clone().freeze(&base,&cert.tasks,&cert.producer)?;
        let attestation=manifest.attest(&base,&cert.issuer,&cert.object,&bound)?;
        let members:BTreeSet<_>=p.sources.iter().filter(|s|s.0.0=="candidateAt" && s.0.1.starts_with(&group)).collect();
        if members!=manifest.members().collect(){return Err(Error::BadSource)}
        expected.push(attestation);
        issued.insert(key);
    }
    observed.sort();
    expected.sort();
    if observed!=expected{return Err(Error::BadSource)}
    Ok(())
}

struct Bound<'a> {
    package:&'a Package,
    host:&'a dyn Authority,
}
impl Authority for Bound<'_> {
    fn authorized(&self,_:&Package,role:approvals::Role,name:&str,id:&ObjectId,bytes:&[u8])->bool{
        self.host.authorized(self.package,role,name,id,bytes)
    }
}

impl<V:EvidenceVerifier> Reviewed<V> {
    pub fn replay<'a>(
        sources:V,host:&dyn Authority,
        releases:impl IntoIterator<Item=(&'a [u8],&'a Ledger)>
    )->Result<Self,Error>{
        let mut verifier=Self{sources,approved:BTreeMap::new(),inventories:BTreeMap::new()};
        let mut history=History::default();
        let mut parent=None;
        let mut issued=BTreeSet::new();
        for (raw,ledger) in releases {
            let package=history.accept(raw)?;
            check(&package,parent.as_ref(),ledger,host,&mut issued)?;
            if (!ledger.reviews.is_empty() || !ledger.certificates.is_empty())
                && package.sources.iter().any(|s| s.0.0=="validTarget"
                    && s.4==triai_core::package::identity_key(&["inventory","1"]))
            {
                verifier.inventories.insert(package.release.clone(), ledger.clone());
            }
            verifier.approved.insert(package.release.clone(),digest(&package)?);
            package.verify_evidence(&verifier)?;
            parent=Some(package);
        }
        Ok(verifier)
    }

    pub(super) fn matches(&self,p:&Package)->bool{
        self.approved.get(&p.release).is_some_and(|sealed|digest(p).as_ref()==Ok(sealed))
    }
}

impl<V:EvidenceVerifier> EvidenceVerifier for Reviewed<V> {
    fn source(&self,p:&Package,s:&Source,excerpt:&[u8])->bool{
        if s.0.0=="validTarget" {
            if let Some(ledger)=self.inventories.get(&p.release) {
                return self.matches(p) && p.sources.contains(s)
                    && archived(p,&s.1)==Ok(excerpt)
                    && ledger.verify_anchor(p,&self.sources).unwrap_or(false);
            }
        }
        self.approved.contains_key(&p.release)
            && self.sources.source(p,s,excerpt)
            && ((p.sources.first()!=Some(s) && !state(&s.0.0) && s.0.0!="completeCandidates") || self.matches(p))
    }

    fn approval(&self,p:&Package,a:&Approval,input:&[u8],response:&[u8],decision:&[u8])->bool{
        self.matches(p) && p.approvals.contains(a)
            && archived(p,&a.1)==Ok(input)
            && archived(p,&a.2)==Ok(response)
            && archived(p,&a.3)==Ok(decision)
    }
}
