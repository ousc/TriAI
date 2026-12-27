//! Precompiled syntax host. The installation root and the expected manifest
//! digest come from the trusted launcher, never an analysis request. The host
//! must keep this directory immutable and private to the installed build.
//! This module only projects syntax ranges, never lookup certificates.
mod inventory;
#[cfg(test)]
mod live;
mod process;
use crate::{
    contract::{self,Analyzer,Checked,Input,Language,Report,Diagnostic,location::File},
    symbols::Key,workspace::capture::{Capture,File as Source},
};
use std::{ops::Range,path::PathBuf};
use triai_core::package::Nat;

#[derive(Debug,PartialEq,Eq)]
pub enum Error {
    Inventory, Integrity, Unsupported, Unauthorized, Source, TooLarge, Execution, Timeout,
    Output, Contract(contract::Error),
}
#[derive(Debug)]
pub struct Tool {
    executable: PathBuf,
    sha256: String,
}

const LIMIT:usize=64*1024*1024;
const OUTPUT_LIMIT:usize=8*1024*1024;

struct Observations(Report);
impl Analyzer for Observations{
    fn analyze(&self,_:&Input<'_>)->Report{
        Report{facts:self.0.facts.clone(),diagnostics:self.0.diagnostics.clone(),covered:vec![]}
    }
}

impl Tool{
    pub(crate) fn digest(&self)->&str{&self.sha256}

    pub const MAX_SOURCE_BYTES: usize = LIMIT;

    /// Parse one caller-supplied buffer with the pinned grammar. No workspace
    /// access or scope certification. Return the probe's byte ranges only
    /// after validating the entire stream, including reference/call pairing.
    pub fn parse_source(&self, language: Language, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        if bytes.len() > LIMIT { return Err(Error::TooLarge); }
        let id = Nat::from(1);
        let file = File::new(id.clone(), bytes, &Nat::from(bytes.len() as u64))
            .map_err(|_| Error::Source)?;
        let lines = self.run(language, bytes, &|| true)?;
        // Keys are unique within this buffer (decode rejects duplicates).
        // These temporary IDs never become published entities.
        let mut next = 1_u64;
        decode(&file, &id, &lines, |_| {
            next += 1;
            Nat::from(next)
        })?;
        Ok(lines)
    }

    /// Verify an archived observation without consulting a live branch. Keep
    /// the same executable pin, byte limits and cancellation as live capture.
    pub(crate) fn replay(
        &self,language:Language,bytes:&[u8],id:Nat,intern:impl FnMut(Key)->Nat,
        authorized:impl Fn()->bool,
    )->Result<Report,Error>{
        if !authorized(){return Err(Error::Unauthorized)}
        if bytes.len()>LIMIT{return Err(Error::TooLarge)}
        let locations=File::new(id.clone(),bytes,&Nat::from(bytes.len() as u64)).map_err(|_|Error::Source)?;
        let lines=self.run(language,bytes,&authorized)?;
        if !authorized(){return Err(Error::Unauthorized)}
        let report=decode(&locations,&id,&lines,intern)?;
        if !authorized(){return Err(Error::Unauthorized)}
        Ok(report)
    }

    /// Re-check the workspace grant while the child is running. IDs are
    /// allocated only after every frame and byte boundary has been validated.
    pub fn analyze(
        &self,
        workspace:&Capture,
        source:&Source,
        target:&str,
        file:Nat,
        intern:impl FnMut(Key)->Nat,
        authorized:impl Fn()->bool,
    )->Result<Checked,Error>{
        if !authorized(){return Err(Error::Unauthorized)}
        if target.trim().is_empty(){return Err(Error::Contract(contract::Error::MissingTarget))}
        let language=if source.path.ends_with(b".cj"){Language::Cangjie}
            else if source.path.ends_with(b".ets"){Language::ArkTs}
            else{return Err(Error::Unsupported)};
        let slot=source.slot.as_deref();
        let bytes=workspace.source(slot,&source.path).ok_or(Error::Source)?;
        let input=Input{workspace:workspace.snapshot(),slot,target,language,path:&source.path,bytes,producer:"triai-syntax",version:&self.sha256};
        let report=self.replay(language,bytes,file,intern,&authorized)?;
        let result=input.run(&Observations(report)).map_err(Error::Contract)?;
        if !authorized(){return Err(Error::Unauthorized)}
        Ok(result)
    }
}

fn index(text:&str)->Result<usize,Error>{
    if text.is_empty() || !text.bytes().all(|b|b.is_ascii_digit()) ||
        (text.starts_with('0') && text.len()>1){return Err(Error::Output)}
    text.parse().map_err(|_|Error::Output)
}

fn decode(file:&File<'_>,id:&Nat,bytes:&[u8],mut intern:impl FnMut(Key)->Nat)->Result<Report,Error>{
    if bytes.len()>OUTPUT_LIMIT{return Err(Error::TooLarge)}
    if !bytes.is_empty() && !bytes.ends_with(b"\n"){return Err(Error::Output)}
    let text=std::str::from_utf8(bytes).map_err(|_|Error::Output)?;
    let mut report=Report::default();
    let mut pending:Option<Range<usize>>=None;
    let mut rows=vec![];
    let mut seen=std::collections::BTreeSet::new();
    for (i,line) in text.lines().enumerate(){
        if i>=100_000{return Err(Error::TooLarge)}
        let mut parts=line.split('\t');
        let name=parts.next().ok_or(Error::Output)?;
        let lo=index(parts.next().ok_or(Error::Output)?)?;
        let hi=index(parts.next().ok_or(Error::Output)?)?;
        if parts.next().is_some() || (pending.is_some() && name!="call") || (name!="diagnostic" && lo>=hi){
            return Err(Error::Output)
        }
        let role=match name{
            "declaration"=>"decl",
            "reference"=>{pending=Some(lo..hi);"ref"},
            "call"=>{
                let r=pending.take().ok_or(Error::Output)?;
                if r.start<lo || r.end>hi{return Err(Error::Output)}
                "call"
            },
            "diagnostic"=>"diagnostic",
            _=>return Err(Error::Output),
        };
        let (key,row)=file.occurrence(id,0.into(),lo..hi,role,0).map_err(|_|Error::Output)?;
        if role=="diagnostic"{
            report.diagnostics.push(Diagnostic{span:lo..hi,message:"syntax error".to_owned()});
        }else{
            if !seen.insert((role,lo,hi)){return Err(Error::Output)}
            rows.push((key,row,lo..hi,role));
        }
    }
    if pending.is_some(){return Err(Error::Output)}
    let mut reference=None;
    for (key,mut row,span,role) in rows{
        let position=intern(Key::Occurrence(key));
        row.1[0]=position.clone();
        report.facts.push((row,span.clone()));
        match role{
            "ref"=>reference=Some((position,span)),
            "call"=>{
                let (name,range)=reference.take().ok_or(Error::Output)?;
                report.facts.push((("calleeName".into(),vec![position.clone(),name]),range));
                report.facts.push((("tokenRole".into(),vec![position,3.into()]),span));
            }
            _=>{}
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn byte_exact_ranges_share_symbol_keys(){
        let bytes="蜜\r\nf()".as_bytes();
        let f=File::new(8.into(),bytes,&8.into()).unwrap();
        let mut keys=Vec::new();
        let out=decode(&f,&8.into(),b"reference\t5\t6\ncall\t5\t8\ndiagnostic\t8\t8\n",|k|{keys.push(k);(keys.len() as u64).into()}).unwrap();
        assert_eq!(keys[0],Key::Occurrence(triai_core::package::identity_key(&["8","5","6","ref","0"])));
        assert_eq!(out.facts[0].1,5..6);
        assert_eq!(out.facts[1].1,5..8);
        assert_eq!(out.facts[2].0,("calleeName".into(),vec![2.into(),1.into()]));
        assert_eq!(out.diagnostics[0].span,8..8);
        assert!(out.covered.is_empty());
    }

    #[test]
    fn malformed_or_incomplete_ranges_allocate_nothing(){
        let f=File::new(8.into(),"蜜\r\nf()".as_bytes(),&8.into()).unwrap();
        for bad in [
            "declaration\t1\t3\n","declaration\t3\t4\n","declaration\t5\t9\n","declaration\t6\t5\n",
            "reference\t5\t6\n","reference\t5\t6\ncall\t6\t8\n","call\t5\t8\n",
            "declaration\t5\t6\ncompleteScope\t0\t1\n","declaration\t5\t6","diagnostic\t7\t6\n",
        ]{
            assert_eq!(decode(&f,&8.into(),bad.as_bytes(),|_|panic!("invalid output interned")),Err(Error::Output));
        }
    }
}
