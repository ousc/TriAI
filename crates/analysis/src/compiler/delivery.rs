//! Stage compiler observations for publication. A report's invocation and
//! a sidecar's input fingerprint are consistency checks, not issuer authority.
use crate::{
    compiler::Archive,
    contract::{self,Analyzer,Input,Report,Checked},
    imports::Trace,
    publish::{Capture,Key},
};
use sha2::{Digest,Sha256};
use std::collections::BTreeMap;
use triai_core::package::{self,Nat,identity_key};

mod calls;

#[derive(Debug,PartialEq,Eq,serde::Serialize)]
pub enum Kind {
    Types,
    Control{target:Nat,file:Nat},
    Flow,
    Imports,
    /// Compiler-expanded calls and method signatures, in one source file.
    /// See the event schema in delivery/calls.rs. No scope certificate.
    Calls,
}

#[derive(Debug,PartialEq,Eq)]
pub enum Error {
    Stale,
    Unauthorized,
    MissingInputs,
    Projection(crate::projection::Error),
    Contract(contract::Error),
    Package(package::Error),
}

pub struct Delivery {
    pub checked:Checked,
    pub captures:Vec<Capture>,
    pub imports:Vec<Trace>,
    /// Source-backed routes are separate from the compiler's import traces.
    pub named:crate::arkts::imports::Verified,
}

struct Adapter(Report);
impl Analyzer for Adapter{
    fn analyze(&self,_:&Input<'_>)->Report{
        Report{facts:self.0.facts.clone(),diagnostics:self.0.diagnostics.clone(),covered:self.0.covered.clone()}
    }
}

fn stage(kind:&Kind,input:&Input<'_>,archive:&Archive,raw:&[u8],native:&[u8])->Result<(Report,Vec<Trace>),Error>{
    let lang=input.language;
    let source=std::str::from_utf8(input.bytes).map_err(|_|Error::Stale)?;
    let mut imports=vec![];
    let result=match kind{
        Kind::Types if lang == contract::Language::Cangjie =>
            crate::cangjie::types::project(archive, source, raw),
        Kind::Types=>crate::arkts::types::project(archive,source,raw),
        Kind::Calls=>calls::project(lang,archive,source,raw),
        Kind::Flow if lang == contract::Language::ArkTs =>
            crate::arkts::flow::project_native(archive,source,raw,native),
        Kind::Flow=>crate::flow::project(lang,archive,source,raw),
        Kind::Control{target,file} if lang == contract::Language::ArkTs =>
            crate::arkts::control::project_native(archive,source,raw,native,target.clone(),file.clone()),
        Kind::Control{target,file}=>crate::control::project(lang,archive,source,raw,target.clone(),file.clone()),
        Kind::Imports=>crate::imports::project(lang,input.workspace,archive,source,raw).map(|resolved|{
            imports=resolved.traces;
            resolved.report
        }),
    }.map_err(Error::Projection)?;
    Ok((result,imports))
}

fn object(archive:&Archive,kind:&str,bytes:Vec<u8>)->Capture{
    let invocation=&archive.invocation;
    let content=format!("{:x}",Sha256::digest(&bytes));
    Capture{
        object:("compiler".into(),identity_key(&[kind,&invocation.workspace_fingerprint,&invocation.source_key,&content])),
        bytes,
        producer:invocation.producer.clone(),
        version:invocation.version.clone(),
        facts:vec![],
    }
}

/// The host authorizes the original report and each optional sidecar
/// independently. Sidecar bytes describe local IDs, never arbitrary rows.
pub struct Sidecar<'a>{
    pub kind:Kind,
    pub raw:&'a [u8],
    pub dictionary:&'a BTreeMap<Nat,Key>,
}

fn receipt(input:&Input<'_>,archive:&Archive,generated:&BTreeMap<String,String>,uncovered:&std::collections::BTreeSet<String>)->Result<Vec<Capture>,Error>{
    let call=&archive.invocation;
    let issue_bytes=serde_json::to_vec(&(
        "triai-compiler-observation/1",call,&input.workspace.inputs().configuration,
        &input.workspace.inputs().coverage,uncovered,generated,
    )).map_err(|_|Error::Stale)?;
    Ok(vec![
        object(archive,"invocation",issue_bytes),
        object(archive,"report",archive.raw.clone()),
    ])
}

fn captures(pinned:&Pinned<'_>,archive:&Archive,sidecar:Sidecar<'_>,mut records:Vec<Capture>,native:&[u8])->Result<Delivery,Error>{
    let input=&pinned.input;
    if matches!(sidecar.kind, Kind::Calls | Kind::Types) || input.language == contract::Language::ArkTs {
        // Distinct local IDs must not collapse to one entity at publication.
        let keys = sidecar.dictionary.values().collect::<std::collections::BTreeSet<_>>();
        if keys.len() != sidecar.dictionary.len() {
            return Err(Error::Projection(crate::projection::Error::Inconsistent));
        }
    }
    let import_gaps = if sidecar.kind == Kind::Imports && input.language == contract::Language::ArkTs {
        if pinned.arkts.is_none() { return Err(Error::MissingInputs); }
        crate::arkts::imports::check_receipt(native,sidecar.raw,pinned.workspace,pinned.file,pinned.manifest)?
    } else { Vec::new() };
    let (mut report,imports)=stage(&sidecar.kind,input,archive,sidecar.raw,native)?;
    report.diagnostics.extend(import_gaps);
    // Reconcile local export aliases before either copy of the rows exists.
    let named=if let Some(language)=&pinned.arkts && !imports.is_empty(){
        crate::arkts::imports::verify(
            pinned.workspace,pinned.file,pinned.manifest,language.clone(),&imports,sidecar.dictionary,
            &mut report,
        )?
    }else{Default::default()};
    let checked=input.run(&Adapter(report)).map_err(Error::Contract)?;
    let source=Capture::language(&checked,&archive.invocation.workspace_fingerprint,input.target,input.bytes.to_vec(),sidecar.dictionary).map_err(Error::Package)?;
    let mut evidence=object(archive,"sidecar",sidecar.raw.to_vec());
    let keys=sidecar.dictionary.iter().collect::<Vec<_>>();
    let index=serde_json::to_vec(&(
        "triai-compiler-projection/1",&sidecar.kind,&keys,
        &source.object,&evidence.object,archive.invocation.fingerprint(),
        <[u8;32]>::from(Sha256::digest(&archive.raw)),
    )).map_err(|_|Error::Stale)?;
    records.push(object(archive,"projection",index));
    // Keep a second source for every row. The source excerpt uses original
    // offsets, whereas the compiler assertion relies on the full sidecar.
    evidence.facts=source.facts.clone();
    for fact in &mut evidence.facts{fact.span=0..sidecar.raw.len();}
    records.push(evidence);
    records.push(source);
    Ok(Delivery{checked,captures:records,imports,named})
}

use super::bridge::{self,Accepted,Request};
use crate::workspace::{capture::{Capture as Workspace,File},manifest::Manifest};

/// Input observed by the registered exporter in the compiler's source manager.
/// File coordinates are repository-relative raw bytes after mount mapping.
/// Never substitute the requested path or reread a mutable working tree.
pub struct Observed<'a>{
    pub file:&'a File,
    pub source:&'a [u8],
    pub native:&'a [u8],
    pub export:&'a [u8],
    pub generated:BTreeMap<String,String>,
}

impl Observed<'_>{
    /// Canonical bytes for the trusted producer to authenticate at collection.
    pub fn receipt(&self,call:&super::Invocation)->Result<Vec<u8>,bridge::Error>{
        let digest=|bytes:&[u8]|<[u8;32]>::from(Sha256::digest(bytes));
        let generated=self.generated.iter().map(|(name,text)|(name,digest(text.as_bytes()))).collect::<Vec<_>>();
        serde_json::to_vec(&(
            "triai-compiler-collection/1",call.fingerprint(),&self.file.slot,&self.file.path,
            digest(self.source),digest(self.native),digest(self.export),generated,
        )).map_err(|_|bridge::Error::Source)
    }
}

/// A source is always read from the authorized snapshot, never a path from
/// the compiler report. Deletions, symlinks and unknown slots have no bytes.
pub struct Pinned<'a>{
    input:Input<'a>,
    manifest:&'a Manifest,
    workspace:&'a Workspace,
    file:&'a File,
    arkts:Option<tree_sitter::Language>,
}

impl<'a> Pinned<'a>{
    pub fn open(
        workspace:&'a Workspace,
        file:&'a File,
        manifest:&'a Manifest,
        language:contract::Language,
        producer:&'a str,
        version:&'a str,
    )->Result<Self,bridge::Error>{
        let slot=file.slot.as_deref();
        let bytes=workspace.source(slot,&file.path).ok_or(bridge::Error::Source)?;
        let target=manifest.options.get("target").ok_or(bridge::Error::Manifest)?;
        let input=Input{workspace:workspace.snapshot(),slot,target,language,path:&file.path,bytes,producer,version};
        let pinned=Self{input,manifest,workspace,file,arkts:None};
        pinned.request()?;
        Ok(pinned)
    }

    pub fn request(&self)->Result<Request<'a>,bridge::Error>{
        bridge::request(self.input.language,&self.input,self.manifest)
    }

    /// Supply the host's registered grammar, never a language from the report.
    pub fn with_arkts(mut self,language:tree_sitter::Language)->Result<Self,Error>{
        if self.input.language!=contract::Language::ArkTs{return Err(Error::Stale)}
        self.arkts=Some(language);
        Ok(self)
    }

    /// Authenticate a receipt from an independent channel. The normalized
    /// export's own invocation field cannot establish the file actually read.
    pub fn collect(
        &self,
        observed:Observed<'_>,
        authorize:impl FnOnce(&super::Invocation,&[u8])->bool,
    )->Result<Accepted,bridge::Error>{
        if observed.file.slot.as_deref()!=self.input.slot || observed.file.path.as_slice()!=self.input.path
            || observed.source!=self.input.bytes || observed.native.is_empty(){
            return Err(bridge::Error::Source)
        }
        let request=self.request()?;
        let binding=observed.receipt(request.invocation())?;
        let mut accepted=request.accept(observed.export,observed.generated,|call,_,_|authorize(call,&binding))?;
        accepted.collection=Some((binding,observed.native.to_vec()));
        Ok(accepted)
    }

    fn records(&self,accepted:&Accepted)->Result<Vec<Capture>,Error>{
        let archive=accepted.archive();
        if archive.language!=self.input.language ||
            self.request().map_err(|_|Error::Stale)?.invocation()!=&archive.invocation{return Err(Error::Stale)}
        let mut records=receipt(&self.input,archive,accepted.generated(),accepted.uncovered())?;
        if let Some((binding,native))=&accepted.collection{
            records.push(object(archive,"collection",binding.clone()));
            records.push(object(archive,"native",native.clone()));
        }
        Ok(records)
    }

    /// Preserve a failed or partial compiler run without publishing any
    /// semantic assertions. No certificate is issued by this layer.
    pub fn observations(&self,accepted:&Accepted)->Result<Vec<Capture>,Error>{
        let mut records=self.records(accepted)?;
        let bytes=self.input.bytes.to_vec();
        records.push(Capture{
            object:("blob".into(),identity_key(&[format!("{:x}",Sha256::digest(&bytes))])),
            bytes,producer:self.input.producer.into(),version:self.input.version.into(),facts:vec![],
        });
        Ok(records)
    }

    /// Authenticate the sidecar and its local dictionary separately. Only then
    /// decode typed observations and validate ownership through the adapter.
    pub fn project(
        &self,
        accepted:&Accepted,
        sidecar:Sidecar<'_>,
        authorize:impl FnOnce(&Archive,&Sidecar<'_>)->bool,
    )->Result<Delivery,Error>{
        let records=self.records(accepted)?;
        if !accepted.uncovered().is_empty() || accepted.collection.is_none(){return Err(Error::MissingInputs)}
        let archive=accepted.archive();
        if !authorize(archive,&sidecar){return Err(Error::Unauthorized)}
        let dictionary=sidecar.dictionary;
        let raw=sidecar.raw;
        let (_,native)=accepted.collection.as_ref().ok_or(Error::MissingInputs)?;
        let mut delivery=captures(self,archive,sidecar,records,native)?;
        if !delivery.named.origins.is_empty(){
            let routes=delivery.named.origins.iter().map(|(reference,route)|{
                let steps=route.iter().map(|step|(
                    &step.file.slot,&step.file.path,&step.name,&step.exposed
                )).collect::<Vec<_>>();
                (reference,steps,delivery.named.calls.get(reference))
            }).collect::<Vec<_>>();
            let bytes=serde_json::to_vec(&(
                "triai-arkts-named/1",archive.invocation.fingerprint(),
                <[u8;32]>::from(Sha256::digest(raw)),dictionary.iter().collect::<Vec<_>>(),routes,
            )).map_err(|_|Error::Stale)?;
            delivery.captures.push(object(archive,"named",bytes));
        }
        Ok(delivery)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{compiler::{Export,Symbol},contract::{Language,Owner},git::repository::{Registry,tests::Fixture},projection::fixture::data,publish::{Policy,prepare}};
    use triai_core::{package::History,workspace::{Mount,Selection}};
    use serde_json::json;
    #[test]
    fn snapshot_to_approved_observations_to_offline_package(){
        let repo=Fixture::new();
        let mut registry=Registry::default();
        registry.grant("app",&repo.0).unwrap();
        let mut history=History::default();
        let mut bytes=Vec::new();
        let manifest=Manifest{
            producer:"test-only/1".into(),toolchain:"test-fixture".into(),
            options:[("target".into(),"app".into()),("moduleRoots".into(),"[]".into())].into(),
            arguments:vec![],external:[("sdk".into(),"fixture".into())].into(),
            requested:["src".into(),"sdk".into()].into(),covered:["src".into(),"sdk".into()].into()
        };
        let policy=Policy{versions:[("test-only".into(),("1".into(),Owner::Language))].into()};
        for (language,name,source,lo) in [
            (Language::Cangjie,"api.cj",include_bytes!("../../../../fixtures/languages/cangjie/before.cj").as_slice(),45),
            (Language::ArkTs,"api.ets",include_bytes!("../../../../fixtures/languages/arkts/before.ets").as_slice(),41)
        ]{
            std::fs::write(repo.0.join(name),source).unwrap();
            let alias=format!("copy-{name}");
            std::fs::write(repo.0.join(&alias),source).unwrap();
            repo.git(&["add",name,&alias]);
            repo.git(&["commit","-q","-m",name]);
            let mount=Mount{repository:"app".into(),selection:Selection::Branch("main".into())};
            let snapshot=manifest.prepare("w".into(),mount,BTreeMap::new()).unwrap().inputs.resolve(|m|registry.resolve(m).ok()).unwrap();
            let work=Workspace::from_snapshot(&registry,snapshot).unwrap();
            let file=File{slot:None,path:name.as_bytes().to_vec()};
            let pinned=Pinned::open(&work,&file,&manifest,language,"test-only","1").unwrap();
            let request=pinned.request().unwrap();
            let report=Export{invocation:request.invocation().fingerprint(),success:true,modules:vec![],
                symbols:vec![Symbol{name:"lookup".into(),span:lo..lo+6,resolved_type:Some("fixture".into())}],
                expansions:vec![],issues:vec![]};
            let raw=serde_json::to_vec(&report).unwrap();
            let pin:[u8;32]=Sha256::digest(&raw).into();
            let native=format!("fixture diagnostic stream for {name}");
            let observed=||Observed{file:&file,source,native:native.as_bytes(),export:&raw,generated:BTreeMap::new()};
            let binding=observed().receipt(request.invocation()).unwrap();
            let copy=File{slot:None,path:alias.into_bytes()};
            assert_eq!(work.source(None,&copy.path),Some(source));
            let mounted=File{slot:Some("dep".into()),path:file.path.clone()};
            for invalid in [
                Observed{file:&copy,..observed()},
                Observed{file:&mounted,..observed()},
                Observed{source:b"edited",..observed()},
                Observed{native:b"",..observed()},
            ]{
                assert_eq!(pinned.collect(invalid,|_,_|panic!("mismatched source")).unwrap_err(),bridge::Error::Source);
            }
            for changed in [
                Observed{native:b"other run",..observed()},
                Observed{export:b"changed",..observed()},
                Observed{generated:BTreeMap::from([("out".into(),"different".into())]),..observed()},
            ]{
                assert_eq!(pinned.collect(changed,|_,b|b==binding).unwrap_err(),bridge::Error::Unauthorized);
            }
            let accepted=pinned.collect(observed(),|_,b|b==binding).unwrap();
            let normalized=request.accept(&raw,BTreeMap::new(),|_,h,_|h==pin).unwrap();
            calls::tests::check_delivery(&pinned, &accepted, source, lo, &policy);
            let mut side:serde_json::Value=serde_json::from_slice(&data(accepted.archive(),&[json!({"Variable":7})])).unwrap();
            side["events"][0]["span"]=json!({"start":lo,"end":lo+6});
            let side=serde_json::to_vec(&side).unwrap();
            let dict=BTreeMap::from([(7.into(),("symbol".into(),identity_key(&[name,"lookup"])))]);
            let view=||Sidecar{kind:Kind::Types,raw:&side,dictionary:&dict};
            assert!(matches!(pinned.project(&normalized,view(),|_,_|panic!("no native receipt")),Err(Error::MissingInputs)));
            assert!(matches!(pinned.project(&accepted,view(),|_,_|false),Err(Error::Unauthorized)));
            let delivery=pinned.project(&accepted,view(),|_,s|s.raw==side && s.dictionary==&dict).unwrap();
            let package=prepare(&history,name,&policy,&delivery.captures).unwrap();
            assert_eq!(package.rows.len(),1);
            assert_eq!(package.sources.len(),2);
            assert!(package.objects.iter().any(|(_,b)|b==&raw));
            assert!(package.objects.iter().any(|(_,b)|b==&binding));
            assert!(package.objects.iter().any(|(_,b)|b.as_slice()==native.as_bytes()));
            assert!(package.objects.iter().any(|(_,b)|b==&side));
            bytes.push(serde_json::to_vec(&package).unwrap());
            history.accept(bytes.last().unwrap()).unwrap();
            // A generated file alone is not proof of its source coordinates.
            // Preserve the authorized failed observation, never its assertions.
            let mut partial=report.clone();
            partial.expansions.push(crate::compiler::Expansion{
                generated:"out".into(),generated_span:0..6,source:None
            });
            let generated=BTreeMap::from([("out".into(),"lookup".into())]);
            let partial_raw=serde_json::to_vec(&partial).unwrap();
            let partial_run=pinned.collect(Observed{export:&partial_raw,generated,..observed()},|_,_|true).unwrap();
            let archived=pinned.observations(&partial_run).unwrap();
            assert!(archived.iter().all(|record|record.facts.is_empty()));
            assert!(archived.iter().any(|record|record.bytes==partial_raw));
            assert!(matches!(pinned.project(&partial_run,view(),|_,_|panic!("missing origin")),
                Err(Error::MissingInputs)));
            if language==Language::ArkTs {
                partial.expansions.clear();
                partial.modules.push("missing-sdk-module".into());
                let unresolved=pinned.collect(Observed{export:&serde_json::to_vec(&partial).unwrap(),
                    ..observed()},|_,_|true).unwrap();
                assert!(matches!(pinned.project(&unresolved,view(),|_,_|panic!("missing declaration")),
                    Err(Error::MissingInputs)));
            }
            let failed=Export{success:false,issues:vec![(lo..lo+6,"unresolved".into())],..report};
            let raw=serde_json::to_vec(&failed).unwrap();
            let failure=pinned.collect(Observed{export:&raw,..observed()},|_,_|true).unwrap();
            let rejected=pinned.observations(&failure).unwrap();
            assert!(rejected.iter().all(|c|c.facts.is_empty()));
            assert!(rejected.iter().any(|c|c.bytes==raw));
            assert!(matches!(pinned.project(&failure,view(),|_,_|true),Err(Error::Projection(_))));
        }
        registry.revoke("app");
        drop(repo);
        let mut restored=History::default();
        for raw in bytes{
            let package=restored.accept(&raw).unwrap();
            assert_eq!(package.rows[0].0,"typeVariable");
            assert!(package.sources.iter().any(|(_,id,lo,hi,_)|{
                let original=&package.objects.iter().find(|(key,_)|key==id).unwrap().1;
                let lo=usize::try_from(&lo.0).unwrap();
                let hi=usize::try_from(&hi.0).unwrap();
                &original[lo..hi]==b"lookup"
            }));
        }
    }
}
