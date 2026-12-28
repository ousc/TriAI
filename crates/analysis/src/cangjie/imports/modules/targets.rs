//! Reconcile two authenticated post-SEMA reports. A hit refers to one
//! direct call and its selected source declaration, never all names in a scope.
use super::{Capture, Diagnostic, Directory, Error, Invocation, Language, Manifest,
    Modules, Observed, Origin, Pinned, Position, Root, Source, collect_modules, identifier, parse};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,ops::Range};

mod publish;
pub use publish::{NamedContext,project_named};

#[derive(Deserialize)]
struct Identity(Vec<u8>,Vec<u8>,Vec<u8>);
#[derive(PartialEq, Eq)]
struct Key {
    package: String,
    name: String,
    signature: String,
}

impl Identity {
    fn key(self)->Result<Key,Error> {
        let decode=|s|String::from_utf8(s).map_err(|_|Error::InvalidBytes);
        let key=Key{package:decode(self.0)?,name:decode(self.1)?,signature:decode(self.2)?};
        if !key.package.split('.').all(identifier) || !identifier(&key.name)
            || key.signature.trim().is_empty() || key.signature.chars().any(char::is_control) {
            return Err(Error::Inconsistent)
        }
        Ok(key)
    }
}

type Point=[usize;3];
type Call=(Point,Point,Point,Point,Identity);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Semantic {
    format: String,
    exports: Vec<(Point,Identity)>,
    calls: Vec<Call>,
}

impl Semantic {
    fn checked(self)->Result<Self,Error> {
        if self.format!="triai-cjc-imports/1" || self.exports.len()>100_000 || self.calls.len()>100_000 {
            return Err(Error::Inconsistent)
        }
        Ok(self)
    }
}

fn coordinates(text:&str)->Source<'_>{
    Source{text,lines:std::iter::once(0).chain(text.match_indices('\n').map(|(i,_)|i+1)).collect()}
}

fn offset(source:&Source<'_>,file:usize,[id,line,column]:Point)->Result<usize,Error>{
    if id!=file || line==0 || column==0 {return Err(Error::InvalidSpan)}
    let start=source.lines.get(line-1).ok_or(Error::InvalidSpan)?;
    let at=start.checked_add(column-1).ok_or(Error::InvalidSpan)?;
    if source.lines.get(line).is_some_and(|limit|at>=*limit) || !source.text.is_char_boundary(at){
        return Err(Error::InvalidSpan)
    }
    Ok(at)
}

/// Opaque, valid only for the authorized single-source package build.
pub struct Exports {
    captures:Vec<crate::publish::Capture>,
    frontend_sha256:String,
    workspace:String,
    slot:String,
    path:Vec<u8>,
    artifact:String,
    invocation:[u8;32],
    native_sha256:[u8;32],
    declarations:Vec<(Key,Range<usize>)>,
}

/// `authorize` must bind this exact collection receipt and the actual CJO
/// output to the same single-file package build. Merely observing a dump
/// and an unrelated file with the right package name is insufficient.
pub fn collect_exports(
    workspace:&Capture,manifest:&Manifest,version:&str,observed:Observed<'_>,artifact:[u8;32],
    authorize:impl FnOnce(&Invocation,&[u8],&[u8;32])->bool,
)->Result<Exports,Error>{
    let file=observed.file;
    let native=observed.native;
    let text=std::str::from_utf8(observed.source).map_err(|_|Error::InvalidBytes)?;
    let slot=file.slot.as_deref().ok_or(Error::Stale)?;
    let pinned=Pinned::open(workspace,file,manifest,Language::Cangjie,"cjc-frontend",version)
        .map_err(|_|Error::Stale)?;
    let accepted=pinned.collect(observed,|call,receipt|authorize(call,receipt,&artifact)).map_err(|_|Error::Stale)?;
    let archive=accepted.archive();
    if !archive.report.success || !accepted.uncovered().is_empty(){return Err(Error::FailedCompilation)}
    let roots:Vec<Root>=serde_json::from_str(manifest.options.get("cangjie.importRoots")
        .map_or("[]",String::as_str)).map_err(|_|Error::InvalidBytes)?;
    let call=&archive.invocation;
    let (unit,frontend_sha256)=parse(native,call,&roots)?;
    let semantic=unit.semantic.ok_or(Error::Inconsistent)?.checked()?;
    let source=coordinates(text);
    let mut declarations=Vec::new();
    let mut seen=BTreeSet::new();
    let mut file_id=None;
    let mut package=None;
    for ([id,line,column],identity) in semantic.exports {
        let key=identity.key()?;
        let span=source.token(&Position{line,column},&key.name).ok_or(Error::InvalidSpan)?;
        if *file_id.get_or_insert(id)!=id || package.get_or_insert_with(||key.package.clone())!=&key.package
            || !seen.insert(span.start) || archive.report.symbols.iter()
                .filter(|s|s.span==span && s.name==key.name).count()!=1 {
            return Err(Error::Inconsistent)
        }
        declarations.push((key,span));
    }
    let artifact=format!("{:x}",sha2::digest::Output::<Sha256>::from(artifact));
    let captures=pinned.observations(&accepted).map_err(|_|Error::Inconsistent)?;
    Ok(Exports{captures,frontend_sha256,slot:slot.into(),path:file.path.clone(),artifact,declarations,
        workspace:call.workspace_fingerprint.clone(),invocation:call.fingerprint(),
        native_sha256:Sha256::digest(native).into()})
}

#[derive(Debug,Serialize)]
pub struct Target {
    pub site:Range<usize>,
    pub reference:Range<usize>,
    pub import:Range<usize>,
    pub alias:Option<Range<usize>>,
    pub package:String,
    pub name:String,
    pub signature:String,
    pub origin:Origin,
    pub declaration_file:Vec<u8>,
    pub declaration:Range<usize>,
    pub declaration_invocation:[u8;32],
    pub declaration_native_sha256:[u8;32],
}

pub struct VerifiedCalls {
    pub modules:Modules,
    pub targets:Vec<Target>,
}

fn unique<T>(mut rows:impl Iterator<Item=T>)->Option<T>{
    let item=rows.next()?;
    rows.next().is_none().then_some(item)
}

/// Re-read the signed input rather than accepting externally editable
/// candidates as facts. Missing SEMA, ambiguous aliases and unproven outputs
/// retain the import observation, without a target or completeness claim.
pub fn verify_calls(
    workspace:&Capture,manifest:&Manifest,version:&str,observed:Observed<'_>,
    authorize:impl FnOnce(&Invocation,&[u8])->bool,
    lookup:impl FnMut(Directory<'_>,&str)->Result<Option<[u8;32]>,Error>,
    dependencies:&[Exports],
)->Result<VerifiedCalls,Error>{
    let caller=observed.file.slot.as_deref();
    let text=std::str::from_utf8(observed.source).map_err(|_|Error::InvalidBytes)?;
    let mut modules=collect_modules(workspace,manifest,version,observed,authorize,lookup)?;
    let mut targets=Vec::new();
    let Some(semantic)=modules.semantic.take() else {
        modules.diagnostics.push(Diagnostic{span:0..text.len(),message:"no CJC resolved calls".into()});
        return Ok(VerifiedCalls{modules,targets})
    };
    let source=coordinates(text);
    let fingerprint=workspace.snapshot().fingerprint();
    type Directed=(String,Vec<u8>,std::collections::BTreeMap<String,Option<String>>);
    let directed=serde_json::from_slice::<Directed>(&workspace.snapshot().inputs().configuration)
        .ok().filter(|(tag,_,_)|tag=="bindings/1").map(|(_,_,slots)|slots);
    let mut seen=BTreeSet::new();
    let mut file_id=None;
    for (lo,hi,start,end,id) in semantic.checked()?.calls {
        let file=*file_id.get_or_insert(lo[0]);
        let reference=offset(&source,file,lo)?..offset(&source,file,hi)?;
        let site=offset(&source,file,start)?..offset(&source,file,end)?;
        if site.start!=reference.start || reference.is_empty() || reference.end>=site.end
            || !seen.insert(reference.start) {return Err(Error::InvalidSpan)}
        let local=text.get(reference.clone()).ok_or(Error::InvalidSpan)?;
        let key=id.key()?;
        let selected=(||{
            let row=unique(modules.records.iter().filter(|row|{
                let Some((_,name))=row.import.original.rsplit_once('.') else{return false};
                row.import.alias.as_ref().map_or(name,|(alias,_)|alias.as_str())==local
            }))?;
            let origin=row.candidate.as_ref()?;
            if caller==Some(origin.slot.as_str()) || row.import.span.end>site.start
                || directed.as_ref().is_some_and(|slots|slots.get(&origin.slot).map(Option::as_deref)!=Some(caller))
                || (directed.is_none() && caller.is_some())
                || row.import.original.rsplit_once('.')!=Some((key.package.as_str(),key.name.as_str())) {
                return None
            }
            let package=unique(dependencies.iter().filter(|d|d.workspace==fingerprint &&
                d.frontend_sha256==modules.frontend_sha256 &&
                d.slot==origin.slot && d.artifact==origin.sha256))?;
            let (decl,at)=unique(package.declarations.iter()
                .filter(|(d,_)|d.package==key.package && d.name==key.name))?;
            if decl!=&key {return None}
            Some(Target{site,reference:reference.clone(),import:row.import.span.clone(),
                alias:row.import.alias.as_ref().map(|(_,span)|span.clone()),origin:origin.clone(),
                package:key.package,name:key.name,signature:key.signature,
                declaration_file:package.path.clone(),declaration:at.clone(),
                declaration_invocation:package.invocation,declaration_native_sha256:package.native_sha256})
        })();
        if let Some(target)=selected {targets.push(target)}
        else {modules.diagnostics.push(Diagnostic{span:reference,message:"unconfirmed external call".into()})}
    }
    Ok(VerifiedCalls{modules,targets})
}
