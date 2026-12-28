//! S13 migration plans, never observations of a live database. Recognizes
//! direct Python sqlite3 connections and numbered V<integer>__*.sql files.
//! All reads are in a frozen tree. No driver, SQL runtime or script is invoked.
use super::observation::Id;
use crate::{runtime::{Kind, Report}, workspace::frozen::{Frozen, Item}};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

pub mod agent;
pub mod entities;
pub mod incremental;
pub mod pipeline;
pub mod queries;
pub mod verify;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error { Missing, Unsupported, Invalid, Conflict, Limit, Unauthorized }

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub path: String,
    pub object: Id,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct Connection {
    pub deployment: Id,
    pub snapshot: String,
    pub factory: Source,
    pub assignment: Option<Source>,
    pub config: Option<Source>,
    pub driver: &'static str,
    pub dialect: &'static str,
    /// Scope the database path by deployment (including its working directory).
    pub catalog: Id,
    pub namespace: &'static str,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Mode { Explicit, AtomicFile }

pub struct Input<'a> {
    pub deployment: Id,
    pub factory: &'a str,
    pub config: Option<&'a str>,
    pub directory: &'a str,
    pub through: u64,
    pub mode: Mode,
}

fn bytes<'a>(frozen:&'a Frozen,path:&str) -> Result<&'a str> {
    let Some(Item::File{bytes,..}) = frozen.files.get(path.as_bytes()) else {return Err(Error::Missing)};
    if bytes.len()>2*1024*1024 {return Err(Error::Limit);}
    if bytes.contains(&0) {return Err(Error::Invalid);}
    std::str::from_utf8(bytes).map_err(|_|Error::Unsupported)
}

fn location(path:&str, text:&str, span:Range<usize>) -> Source {
    Source {path:path.into(),object:Sha256::digest(text.as_bytes()).into(),span}
}

fn literal(text:&str) -> Result<&str> {
    let quote = text.chars().next().filter(|c|matches!(c,'\''|'"')).ok_or(Error::Unsupported)?;
    text.strip_prefix(quote).and_then(|s|s.strip_suffix(quote))
        .filter(|s|!s.contains([quote,'\\']) && !s.is_empty()).ok_or(Error::Unsupported)
}

pub fn connection(frozen:&Frozen, input:&Input<'_>) -> Result<Connection> {
    let snapshot=frozen.content_id().ok_or(Error::Missing)?;
    let text = bytes(frozen,input.factory)?;
    let mut driver = false;
    let mut env = false;
    let mut names = BTreeMap::new();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end();
        let start = offset;
        offset += raw.len();
        match line {
            "import sqlite3" => { driver=true; continue; }
            "import os" => { env=true; continue; }
            _ if line.is_empty() || line.starts_with('#') => continue,
            _ => {}
        }
        let (name,rhs) = line.split_once('=').ok_or(Error::Unsupported)?;
        let name = name.trim_end();
        let rhs = rhs.trim_start();
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit()
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c==b'_')
            || matches!(name,"os"|"sqlite3") || names.contains_key(name) {return Err(Error::Unsupported);}
        let Some(arg) = rhs.strip_prefix("sqlite3.connect(").and_then(|s|s.strip_suffix(')')) else {
            // Do not step across arbitrary calls, rebinding or computed paths.
            if let Some(key)=rhs.strip_prefix("os.environ[").and_then(|s|s.strip_suffix(']')) {
                if !env {return Err(Error::Missing);}
                literal(key)?;
            } else {
                literal(rhs)?;
            }
            names.insert(name,(rhs,start..start+line.len()));
            continue;
        };
        if !driver {return Err(Error::Missing);}
        let arg = arg.trim();
        let assignment = names.get(arg).map(|(_,span)|location(input.factory,text,span.clone()));
        let expr = names.get(arg).map_or(arg,|(value,_)|*value);
        let (db,config) = if let Some(key) = expr.strip_prefix("os.environ[").and_then(|s|s.strip_suffix(']')) {
            if !env {return Err(Error::Missing);}
            let key = literal(key)?;
            let path = input.config.ok_or(Error::Missing)?;
            let config = bytes(frozen,path)?;
            let mut value = None;
            let mut pos = 0;
            for row in config.split_inclusive('\n') {
                let trimmed = row.trim_end_matches(['\r','\n']);
                let span = pos..pos+trimmed.len();
                pos += row.len();
                if trimmed.starts_with('#') || trimmed.is_empty() {continue;}
                let (k,v) = trimmed.split_once('=').ok_or(Error::Unsupported)?;
                if k==key {
                    if value.is_some() || v.is_empty() || v.trim()!=v || v.contains(['#','$','"','\'','\\']) {
                        return Err(Error::Invalid);
                    }
                    value=Some((v,Some(location(path,config,span))));
                }
            }
            value.ok_or(Error::Missing)?
        } else { (literal(expr)?,None) };
        if db==":memory:" || db.starts_with("file:") || db.chars().any(char::is_control) {
            return Err(Error::Unsupported);
        }
        let mut identity = Sha256::new();
        identity.update(b"sqlite3/main\0");
        identity.update(input.deployment);
        identity.update(db.as_bytes());
        return Ok(Connection {
            deployment:input.deployment,snapshot:snapshot.into(),factory:location(input.factory,text,start..start+line.len()),
            assignment,config,driver:"sqlite3",dialect:"sqlite",catalog:identity.finalize().into(),namespace:"main",
        });
    }
    Err(Error::Missing)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub generation: u64,
    pub name: String,
    /// Exact type, qualifiers and constraints remain in this excerpt.
    pub declaration: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub generation: u64,
    pub declaration: Source,
    pub columns: Vec<Column>,
}

pub type Catalog = BTreeMap<String,Table>;

#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct State {
    pub committed: Arc<Catalog>,
    pub pending: Option<Arc<Catalog>>,
}

impl State {
    pub fn visible(&self) -> &Catalog {
        self.pending.as_ref().unwrap_or(&self.committed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome { Begin, Commit, Rollback, Changed, Unchanged, Failed, Unresolved }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub version: u64,
    pub source: Source,
    pub outcome: Outcome,
    /// On a statement abort, the active transaction retains this prefix.
    /// A transaction abort instead restores before.committed.
    pub before: State,
    pub after: State,
}

pub struct History<'a> {
    pub frozen: &'a Frozen,
    pub connection: Connection,
    pub mode: Mode,
    pub through: u64,
    pub steps: Vec<Step>,
    pub state: State,
    pub failure: Option<Error>,
    pub failure_record: Option<Report>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Abort {
    deployment: Id,
    catalog: Id,
    snapshot: String,
    path: String,
    atomic_file: bool,
    version: u64,
    migration: Id,
    statement: usize,
    rollback: bool,
}

#[derive(Debug)]
struct Token<'a> {
    raw: &'a str,
    start: usize,
    end: usize,
}

fn lex(text:&str) -> Result<Vec<Token<'_>>> {
    let b = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i<b.len() {
        let start = i;
        let c = b[i];
        i+=1;
        match c {
            c if c.is_ascii_whitespace() => continue,
            b'-' if b.get(i)==Some(&b'-') => {
                while i<b.len() && b[i]!=b'\n' {i+=1;}
                continue;
            }
            b'/' if b.get(i)==Some(&b'*') => {
                i+=1;
                let n = text[i..].find("*/").ok_or(Error::Invalid)?;
                i+=n+2;
                continue;
            }
            b'\''|b'"'|b'`'|b'[' => {
                let close = if c==b'[' {b']'} else {c};
                loop {
                    let v = *b.get(i).ok_or(Error::Invalid)?;
                    i+=1;
                    if v==close {
                        if c!=b'[' && b.get(i)==Some(&close) { i+=1; } else { break; }
                    }
                }
            }
            c if c.is_ascii_alphanumeric() || c>=128 || c==b'_' => {
                while i<b.len() && (b[i].is_ascii_alphanumeric() || b[i]>=128 || matches!(b[i],b'_'|b'$')) {i+=1;}
            }
            _ => {}
        }
        if tokens.len()>=100_000 {return Err(Error::Limit);}
        tokens.push(Token {raw:text.get(start..i).ok_or(Error::Invalid)?, start,end:i});
    }
    Ok(tokens)
}

fn identifier(raw:&str) -> Result<String> {
    let text = if let Some(s) = raw.strip_prefix('[').and_then(|s|s.strip_suffix(']')) {
        s.to_owned()
    } else if raw.starts_with(['"', '`']) {
        let q = &raw[..1];
        raw[1..].strip_suffix(q).ok_or(Error::Invalid)?.replace(&q.repeat(2),q)
    } else {
        if !raw.as_bytes().first().is_some_and(|c|c.is_ascii_alphabetic() || *c==b'_' || *c>=128) {
            return Err(Error::Unsupported);
        }
        raw.to_owned()
    };
    if text.is_empty() || text.len()>255 || text.chars().any(char::is_control) {return Err(Error::Invalid);}
    Ok(text.to_ascii_lowercase())
}

struct Parser<'a> {
    rest:&'a [Token<'a>],
    source:&'a Source,
    serial:&'a mut u64,
}

impl Parser<'_> {
    fn take(&mut self, keyword:&str) -> bool {
        if self.rest.first().is_none_or(|v|!v.raw.eq_ignore_ascii_case(keyword)) { return false; }
        self.rest=&self.rest[1..];
        true
    }
    fn require(&mut self, keyword:&str) -> Result<()> {
        if self.take(keyword) {Ok(())} else {Err(Error::Unsupported)}
    }
    fn name(&mut self) -> Result<String> {
        let (t,tail) = self.rest.split_first().ok_or(Error::Invalid)?;
        self.rest=tail;
        identifier(t.raw)
    }
    fn table(&mut self) -> Result<String> {
        let first = self.name()?;
        if !self.take(".") {return Ok(first);}
        if first!="main" {return Err(Error::Unsupported);}
        self.name()
    }
    fn generation(&mut self) -> Result<u64> {
        *self.serial = self.serial.checked_add(1).ok_or(Error::Limit)?;
        Ok(*self.serial)
    }
    fn finish(&self) -> Result<()> {
        if self.rest.is_empty() {Ok(())} else {Err(Error::Unsupported)}
    }
    fn column(&mut self) -> Result<Column> {
        let first = self.rest.first().ok_or(Error::Invalid)?;
        if ["constraint","primary","foreign","unique","check"].iter().any(|k|first.raw.eq_ignore_ascii_case(k)) {
            return Err(Error::Unsupported);
        }
        let start=first.start;
        let mut end=first.end;
        let name=self.name()?;
        let mut depth=0;
        while let Some(v)=self.rest.first() {
            match v.raw {
                ","|")" if depth==0 => break,
                "(" => depth+=1,
                ")" => depth-=1,
                _ => {}
            }
            end=v.end;
            self.rest=&self.rest[1..];
        }
        if depth!=0 {return Err(Error::Invalid);}
        let declaration=Source{span:start..end,..self.source.clone()};
        Ok(Column { generation:self.generation()?,name,declaration })
    }
    fn ddl(&mut self, schema:&mut Catalog) -> Result<Outcome> {
        if self.take("create") {
            self.require("table")?;
            let optional=self.take("if");
            if optional {self.require("not")?;self.require("exists")?;}
            let name=self.table()?;
            self.require("(")?;
            let mut columns=Vec::new();
            let mut seen=std::collections::BTreeSet::new();
            loop {
                let column=self.column()?;
                if !seen.insert(column.name.clone()) {return Err(Error::Conflict);}
                columns.push(column);
                if !self.take(",") {break;}
            }
            self.require(")")?;
            self.finish()?;
            if schema.contains_key(&name) {
                return if optional {Ok(Outcome::Unchanged)} else {Err(Error::Conflict)};
            }
            schema.insert(name,Table{generation:self.generation()?,declaration:self.source.clone(),columns});
        } else if self.take("drop") {
            self.require("table")?;
            let optional=self.take("if");
            if optional {self.require("exists")?;}
            let name=self.table()?;
            self.finish()?;
            if schema.remove(&name).is_none() {
                return if optional {Ok(Outcome::Unchanged)} else {Err(Error::Conflict)};
            }
        } else {
            self.require("alter")?;
            self.require("table")?;
            let name=self.table()?;
            let table=schema.get_mut(&name).ok_or(Error::Conflict)?;
            if self.take("add") {
                self.take("column");
                let column=self.column()?;
                self.finish()?;
                if table.columns.iter().any(|c|c.name==column.name) {return Err(Error::Conflict);}
                table.columns.push(column);
            } else if self.take("drop") {
                self.take("column");
                let column=self.name()?;
                self.finish()?;
                if table.columns.len()==1 {return Err(Error::Conflict);}
                let n=table.columns.iter().position(|c|c.name==column).ok_or(Error::Conflict)?;
                table.columns.remove(n);
            } else {
                self.require("rename")?;
                if self.take("to") {
                    let next=self.name()?;
                    self.finish()?;
                    if schema.contains_key(&next) { return Err(Error::Conflict); }
                    let old=schema.remove(&name).ok_or(Error::Conflict)?;
                    schema.insert(next,old);
                } else {
                    self.take("column");
                    let old=self.name()?;
                    self.require("to")?;
                    let next=self.name()?;
                    self.finish()?;
                    if table.columns.iter().any(|c|c.name==next) {return Err(Error::Conflict);}
                    table.columns.iter_mut().find(|c|c.name==old).ok_or(Error::Conflict)?.name=next;
                }
            }
        }
        Ok(Outcome::Changed)
    }
    fn apply(&mut self,state:&mut State,mode:Mode) -> Result<Outcome> {
        let op=if self.take("begin") {
            if !self.take("immediate") && !self.take("exclusive") {self.take("deferred");}
            Outcome::Begin
        } else if self.take("commit") || self.take("end") {
            Outcome::Commit
        } else if self.take("rollback") {
            Outcome::Rollback
        } else {
            let active=state.pending.as_mut().unwrap_or(&mut state.committed);
            return self.ddl(Arc::make_mut(active));
        };
        if mode==Mode::AtomicFile {return Err(Error::Unsupported);}
        self.take("transaction");
        self.finish()?;
        boundary(state,op)
    }
}

fn boundary(state:&mut State,op:Outcome) -> Result<Outcome> {
    match op {
        Outcome::Begin if state.pending.is_none() => state.pending=Some(state.committed.clone()),
        Outcome::Commit => state.committed=state.pending.take().ok_or(Error::Conflict)?,
        Outcome::Rollback => { state.pending.take().ok_or(Error::Conflict)?; }
        _ => return Err(Error::Conflict),
    }
    Ok(op)
}

fn ordered<'a>(frozen:&'a Frozen,input:&Input<'_>) -> Result<BTreeMap<u64,&'a str>> {
    if input.directory.is_empty() || input.directory.len()>4096 ||
        input.directory.split('/').any(|s|s.is_empty()||s=="."||s=="..") {
        return Err(Error::Invalid);
    }
    let prefix=format!("{}/",input.directory);
    if !frozen.entry.scope.iter().any(|p|p.is_empty() || p.as_slice()==input.directory.as_bytes()
        || prefix.as_bytes().strip_prefix(p.as_slice()).is_some_and(|s|s.starts_with(b"/"))) {
        return Err(Error::Missing);
    }
    let mut versions=BTreeMap::new();
    let mut total=0usize;
    for (path,entry) in &frozen.files {
        let Some(file)=path.strip_prefix(prefix.as_bytes()) else {continue};
        let Item::File{bytes,..}=entry else {return Err(Error::Unsupported)};
        if !file.ends_with(b".sql") {continue;}
        if path.len()>4096 {return Err(Error::Limit);}
        let file=std::str::from_utf8(file).map_err(|_|Error::Unsupported)?;
        if file.contains('/') {return Err(Error::Unsupported);}
        let (version,description)=file.strip_prefix('V').and_then(|s|s.split_once("__")).ok_or(Error::Unsupported)?;
        if !version.bytes().all(|b|b.is_ascii_digit()) || description==".sql" {return Err(Error::Invalid);}
        let version=version.parse::<u64>().map_err(|_|Error::Unsupported)?;
        if version>input.through {continue;}
        total=total.checked_add(bytes.len()).ok_or(Error::Limit)?;
        if total>16*1024*1024 || versions.len()>=4096 {return Err(Error::Limit);}
        let path=std::str::from_utf8(path).map_err(|_|Error::Invalid)?;
        if versions.insert(version,path).is_some() {return Err(Error::Conflict);}
    }
    if versions.is_empty() {return Err(Error::Missing);}
    Ok(versions)
}

impl History<'_> {
    fn boundary(&mut self,version:u64,source:Source,op:Outcome) -> Result<()> {
        let before=self.state.clone();
        let outcome=boundary(&mut self.state,op)?;
        self.steps.push(Step{version,source,outcome,before,after:self.state.clone()});
        Ok(())
    }
}

/// Start at the empty structural baseline. Only the host can authenticate a
/// recorder's statement abort. Absence of a report means a conditional plan,
/// never a claim about the catalog, data, constraints or successful execution.
pub fn replay<'a>(frozen:&'a Frozen,input:&Input<'_>,failed:Option<&Report>,
    authorize:impl FnOnce(&Report)->bool) -> Result<History<'a>>
{
    advance(frozen,input,failed,authorize,&mut incremental::Chain::default())
}

fn advance<'a>(frozen:&'a Frozen,input:&Input<'_>,failed:Option<&Report>,
    authorize:impl FnOnce(&Report)->bool,chain:&mut incremental::Chain<'_>) -> Result<History<'a>>
{
    let snapshot=frozen.content_id().ok_or(Error::Missing)?;
    let connection=connection(frozen,input)?;
    let mut abort = if let Some(report)=failed {
        if !authorize(report) || !matches!(&report.header().kind,Kind::Event(_)) {
            return Err(Error::Unauthorized);
        }
        if report.excerpt().len()>8192 {return Err(Error::Limit);}
        let a:Abort=serde_json::from_slice(report.excerpt()).map_err(|_|Error::Invalid)?;
        if a.deployment!=connection.deployment || a.catalog!=connection.catalog
            || a.snapshot!=snapshot || a.atomic_file!=(input.mode==Mode::AtomicFile) {
            return Err(Error::Unauthorized);
        }
        Some(a)
    } else {None};
    let mut history=History{frozen,connection,mode:input.mode,through:input.through,
        steps:Vec::new(),state:State::default(),failure:None,failure_record:failed.cloned()};
    let mut serial=0;
    let mut budget=64*1024*1024usize;
    for (version,path) in ordered(frozen,input)? {
        let text=bytes(frozen,path)?;
        let origin=location(path,text,0..text.len());
        if chain.restore(version,&origin,&mut history,&mut serial,&mut budget)? {
            continue;
        }
        let start=history.steps.len();
        let previous=history.state.clone();
        let generation=serial;
        let allowance=budget;
        let statements=lex(text)?;
        if input.mode==Mode::AtomicFile {
            history.boundary(version,origin.clone(),Outcome::Begin)?;
        }
        for tokens in statements.split(|s|s.raw==";").filter(|t|!t.is_empty()) {
            let span=tokens[0].start..tokens[tokens.len()-1].end;
            let source=Source{span,..origin.clone()};
            let before=history.state.clone();
            // Arc snapshots share untouched transaction boundaries. Bound the
            // retained copies of schemas on the modifying path as well.
            let charge=before.visible().values().try_fold(512usize+path.len(),|sum,t|{
                let table=sum.checked_add(512+t.declaration.path.len()).ok_or(Error::Limit)?;
                t.columns.iter().try_fold(table,|total,c|{
                    total.checked_add(512+c.declaration.path.len()).ok_or(Error::Limit)
                })
            })?;
            budget=budget.checked_sub(charge).ok_or(Error::Limit)?;
            let recorded=abort.as_ref().is_some_and(|a|a.version==version && a.path==path
                && a.migration==origin.object && a.statement==source.span.start);
            let result=if recorded {
                Err(Error::Conflict)
            } else {
                Parser{rest:tokens,source:&source,serial:&mut serial}.apply(&mut history.state,input.mode)
            };
            let outcome=match result {
                Ok(op)=>op,
                Err(reason)=>{
                    history.state=before.clone();
                    let rollback=if recorded {
                        abort.take().ok_or(Error::Missing)?.rollback
                    } else {false};
                    if rollback || input.mode==Mode::AtomicFile {history.state.pending=None;}
                    history.failure=Some(reason);
                    if reason==Error::Conflict {Outcome::Failed} else {Outcome::Unresolved}
                }
            };
            history.steps.push(Step{version,source,outcome,before,after:history.state.clone()});
            if history.failure.is_some() {
                if abort.is_some() {return Err(Error::Invalid);}
                return Ok(history);
            }
        }
        if input.mode==Mode::AtomicFile {
            history.boundary(version,origin.clone(),Outcome::Commit)?;
        }
        chain.record(version,origin,start..history.steps.len(),previous,generation..serial,allowance-budget);
    }
    if abort.is_some() {return Err(Error::Invalid);}
    Ok(history)
}
