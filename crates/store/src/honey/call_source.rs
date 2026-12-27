//! Minimal disclosure for the desktop's R18 source view. Acquire a fresh
//! Native::snapshot for each request: loading it verifies the original archive
//! bytes against the committed manifest. No path or object ID is client input.
use crate::catalog::{self,snapshot::Snapshot};
use triai_core::{
    honey::{self,source::locate},
    interpreter::EvalError,
    package::Nat,
    session::Grant,
};

const LIMIT:usize=64*1024;

#[derive(Debug,PartialEq,Eq)]
pub struct Excerpt{
    pub start:usize,
    pub end:usize,
    pub bytes:Vec<u8>,
}

#[derive(Debug,PartialEq,Eq,Clone,Copy,thiserror::Error)]
pub enum Error{
    #[error("access denied")]
    Forbidden,
    #[error("snapshot expired")]
    Expired,
    #[error("missing, ambiguous or invalid call source")]
    BadSource,
    #[error("call does not match the release")]
    Mismatch,
    #[error("evaluation budget exhausted")]
    Budget,
}

impl From<catalog::Error> for Error{
    fn from(error:catalog::Error)->Self{
        match error{
            catalog::Error::Denied=>Self::Forbidden,
            catalog::Error::Expired=>Self::Expired,
            _=>Self::Mismatch,
        }
    }
}

impl From<honey::Error> for Error{
    fn from(error:honey::Error)->Self{
        match error{
            honey::Error::Evaluation(EvalError::Budget)=>Self::Budget,
            honey::Error::BadSource=>Self::BadSource,
            _=>Self::Mismatch,
        }
    }
}

// The reference is generated from the authenticated publication, never from
// wire data. Comparing every field also detects a self-consistent replacement
// of a source. Calling verify_against here would regenerate that same reference.
fn replay_publication(reference:&honey::Projection,wire:&[u8],budget:usize)->Result<(),Error>{
    let decoded=honey::Honey::decode(wire)?;
    if decoded.projection()!=reference || !decoded.replay(budget)? {
        return Err(Error::Mismatch)
    }
    Ok(())
}

/// args = [target, site, implementation]. The budget bounds each of proof
/// construction from the pinned package and replay from encoded bytes.
pub fn read(snapshot:&Snapshot,grant:&Grant,args:&[Nat;3],budget:usize)->Result<Excerpt,Error>{
    let revision=snapshot.lease().revision(grant)?;
    let package=snapshot.package(grant)?;
    if package.release!=revision.id || package.schema!="triai/1" {return Err(Error::Mismatch)}
    let proof=honey::explain(package,"R18",args,budget)?;
    let projection=proof.projection();
    // Service releases use the protocol version. Content-addressed releases
    // additionally require the exact embedded rule set.
    if revision.rules!="triai/1" && revision.rules!=projection.rules_sha256 {
        return Err(Error::Mismatch)
    }
    snapshot.lease().revision(grant)?;
    replay_publication(projection,&proof.encode()?,budget)?;
    snapshot.lease().revision(grant)?;

    // Projection includes all rows of the input tables, even for unrelated
    // sites. Never use the first matching producer or a caller-selected span.
    let mut facts=projection.rows.iter().filter(|(table,fields)|
        table=="calleeName" && matches!(fields.as_slice(),[site,_] if site==&args[1]));
    let fact=facts.next().ok_or(Error::BadSource)?;
    if facts.next().is_some(){return Err(Error::BadSource)}
    let locations=locate(package,&revision.id,fact)?;
    let [location]=locations.as_slice() else{return Err(Error::BadSource)};
    let source=location.source;
    if projection.sources.binary_search(source).is_err(){return Err(Error::Mismatch)}
    let index=snapshot.sources(grant)?;
    let mut origins=index.origins(fact);
    let origin=origins.next().ok_or(Error::BadSource)?;
    if origins.next().is_some() || origin.object!=source.1 || origin.lo!=source.2 ||
        origin.hi!=source.3 || origin.producer!=source.4{
        return Err(Error::BadSource)
    }
    let manifest=snapshot.objects(grant)?.get(&source.1).ok_or(Error::BadSource)?;
    if manifest.size!=location.original.len() as u64{
        return Err(Error::BadSource)
    }
    let excerpt=bounded(location.original,location.range.clone())?;
    snapshot.lease().revision(grant)?;
    Ok(excerpt)
}

fn bounded(original:&[u8],range:std::ops::Range<usize>)->Result<Excerpt,Error>{
    let bytes=original.get(range.clone()).ok_or(Error::BadSource)?;
    if bytes.is_empty() || bytes.len()>LIMIT{return Err(Error::BadSource)}
    Ok(Excerpt{start:range.start,end:range.end,bytes:bytes.to_vec()})
}

#[test]
fn only_nonempty_bounded_original_bytes_are_returned(){
    let original=vec![0xff;LIMIT+2];
    let excerpt=bounded(&original,1..LIMIT+1).unwrap();
    assert_eq!(excerpt.bytes.len(),LIMIT);
    for invalid in [0..0,1..LIMIT+2,LIMIT+1..LIMIT+3,0..usize::MAX]{
        assert_eq!(bounded(&original,invalid),Err(Error::BadSource));
    }
}

#[cfg(all(test,feature="native"))]
mod tests{
    use super::*;
    use crate::{archive::Archive,catalog::{Catalog,commit::Native}};
    use lbug::{Database,SystemConfig};
    use std::{fs,time::{Duration,Instant}};
    use triai_core::{
        package::{Approval,EvidenceVerifier,ObjectId,Package,Row,Source},
        session::Target,
    };

    const BUDGET:usize=20_000_000;
    struct Fixture;
    impl EvidenceVerifier for Fixture{
        fn source(&self,_:&Package,s:&Source,part:&[u8])->bool{
            matches!(s.4.as_str(),"parser"|"alternate") && part=="蜜".as_bytes()
        }
        fn approval(&self,_:&Package,_:&Approval,_:&[u8],_:&[u8],_:&[u8])->bool{false}
    }

    fn fact<const N:usize>(name:&str,fields:[u64;N])->Row{
        (name.into(),fields.map(Nat::from).to_vec())
    }
    fn input(ambiguous:bool)->Vec<u8>{
        let mut rows=vec![
            fact("targetUnit",[256,256]),fact("validTarget",[256]),
            fact("memberOf",[256,256]),fact("buildPath",[256,256,256]),
            fact("fileIn",[256,256,256,256]),fact("byteSize",[256,4]),
            fact("lexical",[257,256,1]),fact("lexical",[258,256,0]),
            fact("spelling",[257,258,256]),fact("spelling",[258,258,256]),
            fact("completeScope",[256,257]),fact("staticMethod",[258]),
            fact("calleeName",[259,257]),fact("enclosing",[259,256]),
            fact("tokenRole",[259,3]),
        ];
        for pos in 257..=259{rows.push(fact("rangeAt",[pos,256,1,4]));}
        rows.sort();
        let blob=ObjectId::Number(256.into());
        let mut sources:Vec<Source>=rows.iter().map(|row|(
            row.clone(),blob.clone(),1.into(),4.into(),"parser".into()
        )).collect();
        if ambiguous{
            sources.push((fact("calleeName",[259,257]),blob.clone(),1.into(),4.into(),"alternate".into()));
        }
        let p=Package{
            schema:"triai/1".into(),
            release:(if ambiguous{"b"}else{"a"}).into(),
            parent:ambiguous.then(||"a".into()),
            ids:(0..=4).chain(256..=259).map(Nat::from).collect(),
            dictionary:(256..=259).map(|n|(Nat::from(n),"fixture".into(),format!(r#"["{n}"]"#))).collect(),
            objects:vec![(blob,"!蜜".as_bytes().to_vec())],rows,sources,approvals:vec![],
        };
        serde_json::to_vec(&p).unwrap()
    }

    #[test]
    fn replay_rejects_corruption_and_self_consistent_source_substitution(){
        let mut package=Package::parse(&input(false)).unwrap();
        let args=[256,259,258].map(Nat::from);
        let reference=honey::explain(&package,"R18",&args,BUDGET).unwrap();
        let mut wire=reference.encode().unwrap();
        let projection=reference.projection();
        assert_eq!(replay_publication(projection,&wire,BUDGET),Ok(()));
        assert_eq!(replay_publication(projection,&wire,0),Err(Error::Budget));
        wire.pop();
        assert_eq!(replay_publication(projection,&wire,BUDGET),Err(Error::Mismatch));

        // Same release, arguments, truth value and object bytes. Even a
        // validly re-encoded proof with another producer must be rejected.
        let source=package.sources.iter_mut().find(|s|s.0.0=="calleeName").unwrap();
        source.4="alternate".into();
        let replacement=honey::explain(&package,"R18",&args,BUDGET).unwrap().encode().unwrap();
        assert!(honey::Honey::decode(&replacement).unwrap().replay(BUDGET).unwrap());
        assert_eq!(replay_publication(projection,&replacement,BUDGET),Err(Error::Mismatch));
    }

    #[test]
    fn reads_only_the_pinned_proven_call_and_rejects_ambiguous_origins(){
        let root=tempfile::tempdir().unwrap();
        let objects=root.path().join("objects");
        fs::create_dir(&objects).unwrap();
        let db=Database::new(root.path().join("calls.lbug"),SystemConfig::default()
            .max_num_threads(2).buffer_pool_size(128<<20).max_db_size(1<<34)
            .throw_on_wal_replay_failure(true)).unwrap();
        let mut store=Native::open(db,Archive::open(&objects).unwrap(),Fixture).unwrap();
        let grant=store.connect("replay".into()).unwrap();
        let other=store.connect("other".into()).unwrap();
        let expires=Instant::now()+Duration::from_secs(90);
        let rules="triai/1";
        let target=|generation|Target{generation,fingerprint:format!("{generation}")};
        store.observe(target(1)).unwrap();
        store.init(&grant,&input(false),target(1),rules).unwrap();
        let a=store.snapshot(&grant,"a",rules,expires).unwrap();
        store.observe(target(2)).unwrap();
        let next=store.stage(&grant,&input(true),target(2),rules).unwrap();
        store.publish(&grant,next).unwrap();
        let b=store.snapshot(&grant,"b",rules,expires).unwrap();
        let args=[256,259,258].map(Nat::from);
        let wrong=[256,259,257].map(Nat::from);
        assert_eq!(read(&a,&other,&args,BUDGET),Err(Error::Forbidden));
        assert_eq!(read(&a,&grant,&args,0),Err(Error::Budget));
        assert_eq!(read(&a,&grant,&wrong,BUDGET),Err(Error::Mismatch));
        assert_eq!(read(&b,&grant,&args,BUDGET),Err(Error::BadSource));
        let expected=Excerpt{start:1,end:4,bytes:"蜜".as_bytes().to_vec()};
        assert_eq!(read(&a,&grant,&args,BUDGET).unwrap(),expected);
        let original=&a.objects(&grant).unwrap()[&ObjectId::Number(256.into())];
        let file=objects.join(original.key.as_str());
        let offline=root.path().join("offline");
        fs::rename(&file,&offline).unwrap();
        assert!(store.snapshot(&grant,"a",rules,expires).is_err());
        fs::write(&file,b"fake").unwrap();
        assert!(store.snapshot(&grant,"a",rules,expires).is_err());
        fs::remove_file(&file).unwrap();
        fs::rename(offline,file).unwrap();
        let restored=store.snapshot(&grant,"a",rules,expires).unwrap();
        assert_eq!(read(&restored,&grant,&args,BUDGET).unwrap(),expected);
        store.revoke(&grant).unwrap();
        assert_eq!(read(&a,&grant,&args,BUDGET),Err(Error::Forbidden));
    }
}
