//! Assemble a new inventory from only the pinned units requested for this build.
//! It attests to membership, not to exhaustive language or repository coverage.
use super::*;
use std::collections::BTreeSet;
use triai_core::workspace::{Target, snapshot::Publication};

pub(super) fn publication(plan:&Plan,release:&str,fingerprint:&str)->Publication {
    Publication {
        release:release.into(),
        target:Target {generation:plan.generation,fingerprint:fingerprint.into()},
        review_manifest:"empty/1".into(),
        runs:BTreeSet::new(),
    }
}

fn key(kind:&str,component:&str)->Key {
    (kind.into(), identity_key(&[component]))
}

pub(in crate::workspace) fn append(
    capture:&Capture,
    publication:&Publication,
    units:&[Unit],
    outputs:&mut Vec<publish::Capture>,
    policy:&mut Policy,
    cancelled:&dyn Fn()->bool,
)->Result<(),Failure>{
    if units.is_empty() || units.len()!=outputs.len() {return Err(Failure::Invalid)}
    if policy.versions.insert("inventory".into(),("1".into(),Owner::Build)).is_some(){
        return Err(Failure::Unauthorized)
    }
    let snapshot=capture.snapshot();
    let manifest=snapshot.archive(publication).map_err(|_|Failure::Invalid)?;
    let target=key("target",&publication.target.fingerprint);
    let mut facts=vec![Fact {
        name:"validTarget".into(),
        values:vec![Value::Id(target.clone())],
        span:0..manifest.len(),
    }];
    let mut sizes=BTreeSet::new();
    let mut supplemental=Vec::new();
    for (unit,output) in units.iter().zip(outputs.iter()){
        check(cancelled)?;
        let tag=file_id(&unit.source)?;
        if tag!=unit.id {return Err(Failure::Invalid)}
        let revision=match unit.source.slot.as_deref(){
            None=>snapshot.root(),
            Some(slot)=>snapshot.dependency(slot).ok_or(Failure::Missing)?,
        };
        // Use the exact object and file identities consumed by sync_language.
        // Identical bytes on different mount slots share a blob but not a file.
        let blob=&output.object;
        let file=super::super::sync_language::file_key(&tag,&blob.1);
        let path=key("path",&tag);
        let build=key("unit",&tag);
        for (name,fields) in [
            ("targetUnit",vec![target.clone(),build.clone()]),
            ("memberOf",vec![build.clone(),file.clone()]),
            ("buildPath",vec![build,file.clone(),path.clone()]),
            ("fileIn",vec![key("tree",&revision.tree),file,path,blob.clone()]),
        ]{
            facts.push(Fact {
                name:name.into(),
                values:fields.into_iter().map(Value::Id).collect(),
                span:0..manifest.len(),
            });
        }
        // The language adapter owns only syntax. Supply blob size separately
        // so every byte range can be checked against the archived object.
        if unit.producer!=SIZES && sizes.insert(blob){
            let len=output.bytes.len();
            supplemental.push(publish::Capture{
                object:blob.clone(),bytes:output.bytes.clone(),producer:"inventory".into(),version:"1".into(),
                facts:vec![Fact{
                    name:"byteSize".into(),values:vec![Value::Id(blob.clone()),Value::Scalar((len as u64).into())],
                    span:0..len,
                }],
            });
        }
    }
    outputs.extend(supplemental);
    outputs.push(publish::Capture {
        object:key("manifest",&format!("{:x}",Sha256::digest(&manifest))),
        bytes:manifest,producer:"inventory".into(),version:"1".into(),facts,
    });
    Ok(())
}
