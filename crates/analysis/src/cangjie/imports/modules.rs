//! Import metadata from the actual --dump-symbols collection. CJC emits
//! import spellings, not a selected public declaration or a call binding.
//! The output is deliberately independent of scopeLink / completeScope.
use crate::{
    compiler::{Invocation, delivery::{Observed, Pinned}},
    contract::{Diagnostic, Language},
    projection::Error,
    workspace::{capture::Capture, manifest::Manifest},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};
use triai_core::workspace::Snapshot;

pub(super) mod targets;

#[derive(Debug, Serialize)]
pub struct Import {
    pub span: Range<usize>,
    pub original: String,
    pub alias: Option<(String,Range<usize>)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Origin {
    pub slot: String,
    pub commit: String,
    pub root: String,
    pub rank: usize,
    pub relative: String,
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Evidence {
    pub import: Import,
    pub candidate: Option<Origin>,
}

pub struct Modules {
    semantic: Option<targets::Semantic>,
    captures: Vec<crate::publish::Capture>,
    pub frontend_sha256: String,
    pub invocation: [u8;32],
    pub native_sha256: [u8;32],
    pub lock_sha256: [u8;32],
    pub records: Vec<Evidence>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The host checks exact, case-sensitive paths in its read-only build inputs.
/// Fallback covers the compiler cwd, environment paths and SDK, collectively.
/// Ok(None) means proven absent. Missing coverage must return Err.
#[derive(Debug,Clone,Copy)]
pub enum Directory<'a> {
    ImportPath(&'a str),
    Fallback,
}

// Manifest.options["cangjie.importRoots"] is an ordered JSON array. Physical
// paths are compared to argv, never opened. "name" is the logical moduleRoot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    name: String,
    path: String,
    slot: String,
    git: String,
}

#[derive(Deserialize)]
struct Native {
    format: String,
    frontend_sha256: String,
    invocation: [u8;32],
    status: i64,
    argv: Vec<String>,
    stdout_b64: String,
    version_b64: String,
}

#[derive(Deserialize)]
struct Dump { files: Vec<Unit> }
#[derive(Deserialize)]
struct Unit {
    path: String,
    symbols: Vec<Symbol>,
    #[serde(rename="triaiImports")]
    semantic: Option<targets::Semantic>,
}
#[derive(Deserialize)]
struct Position { line: usize, column: usize }

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Symbol {
    import_pos: Option<Position>,
    package_name: Option<String>,
    package_name_pos: Option<Position>,
    as_pos: Option<Position>,
    as_identifier: Option<String>,
    as_identifier_pos: Option<Position>,
}

struct Source<'a> {
    text: &'a str,
    lines: Vec<usize>,
}

impl Source<'_> {
    fn token(&self,pos:&Position,name:&str)->Option<Range<usize>> {
        let start=self.lines.get(pos.line.checked_sub(1)?)?.checked_add(pos.column.checked_sub(1)?)?;
        let end=start.checked_add(name.len())?;
        if end>*self.lines.get(pos.line).unwrap_or(&self.text.len()) || name.is_empty()
            || name.chars().any(char::is_control) || self.text.get(start..end)?!=name {return None}
        Some(start..end)
    }

    fn named(&self,item:Symbol)->Option<Import> {
        let keyword=self.token(item.import_pos.as_ref()?,"import")?;
        let original=item.package_name?;
        let span=self.token(item.package_name_pos.as_ref()?,&original)?;
        let space=|from:usize,to:usize|self.text.get(from..to).is_some_and(|s|!s.is_empty()&&s.trim().is_empty());
        if !space(keyword.end,span.start) || !original.contains('.') ||
            !original.split('.').all(identifier) {return None}
        let alias=match (item.as_pos,item.as_identifier,item.as_identifier_pos) {
            (None,None,None)=>None,
            (Some(pos),Some(name),Some(at)) if identifier(&name)=>{
                let marker=self.token(&pos,"as")?;
                let local=self.token(&at,&name)?;
                if !space(span.end,marker.start) || !space(marker.end,local.start) {return None}
                Some((name,local))
            }
            _=>return None,
        };
        // GetImportedItemFullName drops the trailing wildcard for import-all.
        // Never reinterpret its prefix or a grouped import as a named item.
        let end=alias.as_ref().map_or(span.end,|(_,at)|at.end);
        let tail=self.text[end..].trim_start_matches([' ','\t']);
        if !tail.is_empty() && !tail.starts_with(['\n','\r',';']) && !tail.starts_with("//") {return None}
        Some(Import{span,original,alias})
    }
}

fn identifier(name:&str)->bool {
    name.starts_with(|c:char|c=='_'||c.is_alphabetic()) &&
        name.chars().all(|c|c=='_'||c.is_alphanumeric())
}

fn parse(native:&[u8],call:&Invocation,roots:&[Root])->Result<(Unit,String),Error>{
    let dump:Native=serde_json::from_slice(native).map_err(|_|Error::InvalidBytes)?;
    let version=STANDARD.decode(dump.version_b64).map_err(|_|Error::InvalidBytes)?;
    if dump.format!="triai-cangjie-frontend/1" || dump.invocation!=call.fingerprint()
        || dump.frontend_sha256.len()!=64 || !dump.frontend_sha256.bytes().all(|c|c.is_ascii_hexdigit()&&!c.is_ascii_uppercase())
        || std::str::from_utf8(&version).map_err(|_|Error::InvalidBytes)?.trim()!=format!("Cangjie Compiler: {}",call.version)
        || roots.len()!=call.module_roots.len() {
        return Err(Error::Stale)
    }
    if dump.status!=0 {return Err(Error::FailedCompilation)}
    // Only the collector's inline --cfg form can follow the registered
    // import roots. Do not silently ignore extra search switches.
    if call.options.len()>128 || call.options.chunks(2).any(|pair| pair.len()!=2 ||
        pair[0]!="--cfg" || pair[1].len()>2048 || pair[1].split(',').any(|entry|{
            let Some((key,value))=entry.split_once('=') else {return true};
            !identifier(key) || !key.is_ascii() || value.is_empty()
                || !value.bytes().all(|b|b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
        })) {return Err(Error::Inconsistent)}
    let mut argv=vec!["--dump-symbols","--debug-macro","--diagnostic-format","json","--target",call.target.as_str()];
    let mut paths=BTreeSet::new();
    let mut names=BTreeSet::new();
    for (root,name) in roots.iter().zip(&call.module_roots) {
        if name!=&root.name || !root.path.starts_with('/') || !paths.insert(&root.path)
            || !names.insert(name) || root.git.trim().is_empty() || root.slot.trim().is_empty() {
            return Err(Error::Inconsistent)
        }
        argv.extend(["--import-path",root.path.as_str()]);
    }
    argv.extend(call.options.iter().map(String::as_str));
    argv.push("input.cj");
    if dump.argv.iter().map(String::as_str).ne(argv) {return Err(Error::Stale)}
    let bytes=STANDARD.decode(dump.stdout_b64).map_err(|_|Error::InvalidBytes)?;
    let parsed:Dump=serde_json::from_slice(&bytes).map_err(|_|Error::InvalidBytes)?;
    let mut files=parsed.files.into_iter();
    let file=files.next().ok_or(Error::Inconsistent)?;
    if files.next().is_some() || !(file.path=="input.cj" || file.path.ends_with("/input.cj")) {
        return Err(Error::Stale)
    }
    Ok((file,dump.frontend_sha256))
}

// cjpm/src/config/{lock,dependencies}.cj: ModuleLock version 0. Only git
// entries pinned to an exact commit qualify. Scripts are never dependencies.
fn locks(raw:&[u8])->Result<BTreeMap<String,(String,String)>,Error> {
    let text=std::str::from_utf8(raw).map_err(|_|Error::InvalidBytes)?;
    let doc=toml_edit::Document::parse(text).map_err(|_|Error::InvalidBytes)?;
    let table=doc.as_table();
    if table.get("version").and_then(|v|v.as_integer())!=Some(0) {return Err(Error::Inconsistent)}
    let requires=table.get("requires").and_then(|v|v.as_table_like()).ok_or(Error::Inconsistent)?;
    let mut pins=BTreeMap::new();
    for (name,value) in requires.iter() {
        let dep=value.as_table_like().ok_or(Error::Inconsistent)?;
        if dep.get("path").is_some() {continue}
        if let (Some(git),Some(id))=(dep.get("git").and_then(|v|v.as_str()),
            dep.get("commitId").and_then(|v|v.as_str())) {
            pins.insert(name.to_owned(),(git.to_owned(),id.to_owned()));
        }
    }
    Ok(pins)
}

struct Search<'a> {
    roots: &'a [Root],
    pins: BTreeMap<String,(String,String)>,
    workspace: &'a Snapshot,
    call: &'a Invocation,
}
impl Search<'_> {
    fn candidate(&self,package:&str,lookup:&mut impl FnMut(Directory<'_>,&str)->Result<Option<[u8;32]>,Error>)
        ->Result<Option<Origin>,Error> {
        let module=package.split('.').next().ok_or(Error::Inconsistent)?;
        let Some((git,commit))=self.pins.get(module) else {return Ok(None)};
        // CjoManagerImpl::UpdateSearchPath and FileUtil::FindSerializationFile
        // search *all* nested locations before any flat fallback location.
        for relative in [format!("{module}/{package}.cjo"),format!("{package}.cjo")] {
            for (rank,root) in self.roots.iter().enumerate() {
                let Some(bytes)=lookup(Directory::ImportPath(&root.name),&relative)? else {continue};
                let Some(revision)=self.workspace.dependency(&root.slot) else {return Ok(None)};
                let hash=format!("{:x}",sha2::digest::Output::<Sha256>::from(bytes));
                // A mismatched first hit shadows later files. Do not scan
                // forward looking for one that matches our desired target.
                if git!=&root.git || &revision.commit!=commit || !revision.changes.is_empty()
                    || self.call.declarations.get(package)!=Some(&hash) {return Ok(None)}
                return Ok(Some(Origin{slot:root.slot.clone(),commit:commit.clone(),root:root.name.clone(),
                    rank,relative,sha256:hash}));
            }
            if lookup(Directory::Fallback,&relative)?.is_some(){return Ok(None)}
        }
        Ok(None)
    }
}

/// Authenticate tools/analysis/cangjie/collect.py output against the same
/// snapshot as cjpm.lock. The host supplies immutable CJO digests, including
/// negative lookups. A candidate is not a declaration, visibility or call fact.
pub fn collect_modules(
    workspace:&Capture,manifest:&Manifest,version:&str,observed:Observed<'_>,
    authorize:impl FnOnce(&Invocation,&[u8])->bool,
    mut lookup:impl FnMut(Directory<'_>,&str)->Result<Option<[u8;32]>,Error>,
)->Result<Modules,Error>{
    let file=observed.file;
    let native=observed.native;
    let text=std::str::from_utf8(observed.source).map_err(|_|Error::InvalidBytes)?;
    let pinned=Pinned::open(workspace,file,manifest,Language::Cangjie,"cjc-frontend",version)
        .map_err(|_|Error::Stale)?;
    let accepted=pinned.collect(observed,authorize).map_err(|_|Error::Stale)?;
    let archive=accepted.archive();
    if !archive.report.success {return Err(Error::FailedCompilation)}
    let call=&archive.invocation;
    let raw=workspace.source(file.slot.as_deref(),b"cjpm.lock").ok_or(Error::Stale)?;
    let roots:Vec<Root>=serde_json::from_str(manifest.options.get("cangjie.importRoots")
        .ok_or(Error::Inconsistent)?).map_err(|_|Error::InvalidBytes)?;
    let (unit,frontend_sha256)=parse(native,call,&roots)?;
    let search=Search{roots:&roots,pins:locks(raw)?,workspace:workspace.snapshot(),call};
    let lines=std::iter::once(0).chain(text.match_indices('\n').map(|(i,_)|i+1)).collect();
    let source=Source{text,lines};
    let mut diagnostics=archive.gaps.clone();
    let mut records=Vec::new();
    let mut cache=BTreeMap::<String,Option<Origin>>::new();
    for symbol in unit.symbols {
        let Some(pos)=&symbol.import_pos else {continue};
        let at=source.token(pos,"import").ok_or(Error::InvalidSpan)?;
        let Some(import)=source.named(symbol) else {
            diagnostics.push(Diagnostic{span:at,message:"unsupported or unlocated named import".into()});
            continue
        };
        let (package,_)=import.original.rsplit_once('.').ok_or(Error::Inconsistent)?;
        let candidate=if accepted.uncovered().is_empty(){
            if !cache.contains_key(package) {
                cache.insert(package.to_owned(),search.candidate(package,&mut lookup)?);
            }
            cache.get(package).cloned().flatten()
        }else{None};
        if candidate.is_none() {
            diagnostics.push(Diagnostic{span:import.span.clone(),message:"unresolved cjpm module".into()});
        }
        records.push(Evidence{import,candidate});
    }
    let captures=pinned.observations(&accepted).map_err(|_|Error::Inconsistent)?;
    Ok(Modules{captures,frontend_sha256,semantic:unit.semantic,invocation:call.fingerprint(),native_sha256:Sha256::digest(native).into(),
        lock_sha256:Sha256::digest(raw).into(),records,diagnostics})
}
