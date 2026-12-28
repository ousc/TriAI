//! Literal SQLAlchemy declarative metadata and independently captured SQLite
//! table_xinfo rows. The host selects the module for the effective connection.
//! No imports, decorators, defaults or conversion functions are evaluated.
use super::{Column, Connection, Error, History, Id, Kind, Report, Result, Source, bytes, literal};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use crate::workspace::frozen::Frozen;
use std::{collections::{BTreeMap,BTreeSet}, ops::Range};

/// Taken from the host's selected model set after resolving the connection.
pub struct Selection<'a> {
    pub deployment: Id,
    pub catalog: Id,
    pub path: &'a str,
    pub class: &'a str,
}

#[derive(Debug)]
pub struct Converter {
    pub name: String,
    pub storage_type: String,
    pub source: Source,
    pub bind: Option<Source>,
    pub read: Option<Source>,
}

#[derive(Debug)]
pub struct Field {
    pub owner: String,
    pub declaration: Source,
    pub physical: String,
    pub explicit_name: bool,
    pub annotation: Option<String>,
    pub sql_type: Option<String>,
    pub nullable: Option<bool>,
    pub primary_key: bool,
    pub default: Option<String>,
    pub server_default: Option<String>,
    pub foreign_key: Option<(String,String)>,
    pub converter: Option<Converter>,
}

#[derive(Debug)]
pub struct Embedded {
    pub declaration: Source,
    pub class: String,
    /// Logical field keys in constructor order; retained on inherited fields.
    pub fields: Vec<String>,
}

#[derive(Debug)]
pub struct Entity {
    pub deployment: Id,
    pub catalog: Id,
    pub revision: String,
    pub class: String,
    pub table: String,
    pub class_definition: Source,
    pub declaration: Source,
    pub bases: Vec<Source>,
    pub fields: BTreeMap<String,Field>,
    pub embedded: BTreeMap<String,Embedded>,
}

#[derive(Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedColumn {
    pub cid: usize,
    pub name: String,
    #[serde(rename="type")]
    pub declared_type: String,
    pub notnull: u8,
    #[serde(deserialize_with="Option::deserialize")]
    pub dflt_value: Option<String>,
    pub pk: usize,
    pub hidden: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    deployment: Id,
    catalog: Id,
    namespace: String,
    table: String,
    table_xinfo: Vec<ObservedColumn>,
}

pub struct Observation {
    pub catalog: Id,
    pub deployment: Id,
    pub table: String,
    pub report: Report,
    pub columns: BTreeMap<String,ObservedColumn>,
}

/// Each layer can be absent independently. A row of the live catalog never
/// inherits the migration generation just because its name matches.
pub struct Mapping<'a> {
    pub expected: Entity,
    pub plan: &'a History<'a>,
    pub observed: Option<Observation>,
}

impl Mapping<'_> {
    pub fn planned(&self, field:&str) -> Option<(u64,&Column)> {
        let field=self.expected.fields.get(field)?;
        let table=self.plan.state.committed.get(&self.expected.table)?;
        let column=table.columns.iter().find(|column|column.name==field.physical)?;
        Some((table.generation,column))
    }
    pub fn captured(&self, field:&str) -> Option<&ObservedColumn> {
        let field=self.expected.fields.get(field)?;
        self.observed.as_ref()?.columns.get(&field.physical)
    }
}

fn ident(s:&str) -> Result<&str> {
    if s.is_empty() || s.len()>255 || s.as_bytes()[0].is_ascii_digit()
        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'_') {
        return Err(Error::Unsupported);
    }
    Ok(s)
}

fn physical(s:&str) -> Result<String> {
    if s.is_empty() || s.len()>255 || s.contains('.') || s.chars().any(char::is_control) {
        return Err(Error::Unsupported);
    }
    Ok(s.to_ascii_lowercase())
}

// Split at a top-level comma only. Reject interpolation, escapes and comments
// rather than treating a partly parsed argument as an identifier.
pub(super) fn parts(text:&str) -> Result<Vec<&str>> {
    split_parts(text, ',')
}

pub(super) fn split_parts(text:&str, separator:char) -> Result<Vec<&str>> {
    let mut stack=Vec::new();
    let mut quote=None;
    let mut start=0;
    let mut pieces=Vec::new();
    for (i,c) in text.char_indices() {
        if c=='\\' {return Err(Error::Unsupported);}
        if let Some(q)=quote {
            if c==q {quote=None;}
            continue;
        }
        match c {
            '\''|'"'=>quote=Some(c),
            '('=>stack.push(')'),
            '['=>stack.push(']'),
            ')'|']' if stack.pop()!=Some(c)=>return Err(Error::Invalid),
            c if c==separator && stack.is_empty()=>{
                let piece=text[start..i].trim();
                if piece.is_empty() {return Err(Error::Invalid);}
                pieces.push(piece);
                start=i+1;
            }
            '#'|'{'|'}'|';'=>return Err(Error::Unsupported),
            _=>{}
        }
        if pieces.len()>128 || stack.len()>32 {return Err(Error::Limit);}
    }
    if quote.is_some() || !stack.is_empty() {return Err(Error::Invalid);}
    if !text[start..].trim().is_empty() {pieces.push(text[start..].trim());}
    else if separator!=',' {return Err(Error::Invalid);}
    Ok(pieces)
}

fn call<'a>(expr:&'a str, name:&str) -> Option<&'a str> {
    expr.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

struct Class<'a> {
    bases:Vec<&'a str>,
    head:Range<usize>,
    body:Vec<(&'a str,Range<usize>)>,
}

struct Module<'a> {
    path:&'a str,
    object:Id,
    classes:BTreeMap<&'a str,Class<'a>>,
    root:BTreeSet<&'a str>,
}

impl<'a> Module<'a> {
    fn source(&self, span:Range<usize>) -> Source {
        Source{path:self.path.to_owned(),object:self.object,span}
    }

    fn parse(path:&'a str,text:&'a str) -> Result<Self> {
        if text.contains("\"\"\"") || text.contains("'''") || text.contains('\t') {
            return Err(Error::Unsupported);
        }
        let mut module=Self{path,object:Sha256::digest(text.as_bytes()).into(),
            classes:BTreeMap::new(),root:BTreeSet::from(["DeclarativeBase"])};
        let mut active=None;
        let mut pos=0;
        let mut lines=text.split_inclusive('\n');
        while let Some(raw)=lines.next() {
            let mut line=raw.trim_end();
            let start=pos;
            pos+=raw.len();
            if line.is_empty() || line.trim_start().starts_with('#') {continue;}
            if !line.starts_with(' ') {
                active=None;
                if let Some(rest)=line.strip_prefix("class ") {
                    let rest=rest.strip_suffix(':').or_else(||rest.strip_suffix(": pass")).ok_or(Error::Unsupported)?;
                    let (name,bases)=if let Some((n,list))=rest.split_once('(') {
                        (ident(n)?,parts(list.strip_suffix(')').ok_or(Error::Invalid)?)?)
                    } else {(ident(rest)?,Vec::new())};
                    if module.classes.insert(name,Class{bases,head:start..start+line.len(),body:Vec::new()}).is_some() {
                        return Err(Error::Conflict);
                    }
                    active=Some(name);
                } else if let Some((name,rhs))=line.split_once('=') {
                    if rhs.trim()=="declarative_base()" {
                        module.root.insert(ident(name.trim())?);
                    }
                }
                continue;
            }
            let Some(name)=active else {continue};
            if !line.starts_with("    ") {return Err(Error::Unsupported);}
            if line.starts_with("     ") {continue;}
            let begin=start+4;
            line=line.trim_start();
            if line.contains('=') && !line.starts_with("def ") {
                let mut scanned=0;
                while matches!(parts(line), Err(Error::Invalid)) {
                    if scanned>=64 {return Err(Error::Limit);}
                    pos+=lines.next().ok_or(Error::Invalid)?.len();
                    line=text[begin..pos].trim_end();
                    scanned+=1;
                }
            }
            if line.len()>16384 {return Err(Error::Limit);}
            let class=module.classes.get_mut(name).ok_or(Error::Invalid)?;
            class.body.push((line,begin..begin+line.len()));
        }
        Ok(module)
    }

    fn converter(&self, name:&str) -> Result<Option<Converter>> {
        let Some(class)=self.classes.get(name) else {return Ok(None)};
        if !class.bases.contains(&"TypeDecorator") {return Err(Error::Unsupported);}
        let mut storage=None;
        let mut bind=None;
        let mut read=None;
        for (line,span) in &class.body {
            if let Some((lhs,rhs))=line.split_once('=') {
                if lhs.trim()=="impl" {storage=Some(rhs.trim().to_owned());}
            }
            if line.starts_with("def process_bind_param(") {bind=Some(self.source(span.clone()));}
            if line.starts_with("def process_result_value(") {read=Some(self.source(span.clone()));}
        }
        Ok(Some(Converter{name:name.into(),storage_type:storage.ok_or(Error::Missing)?,
            source:self.source(class.head.clone()),bind,read}))
    }
}

fn boolean(s:&str)->Result<bool> {
    match s { "True"=>Ok(true),"False"=>Ok(false),_=>Err(Error::Unsupported) }
}

impl Module<'_> {
    fn field(&self, owner:&str, key:&str, annotation:Option<&str>, span:Range<usize>, args:&str) -> Result<Field> {
        let mut field=Field{owner:owner.into(),declaration:self.source(span),physical:physical(key)?,
            explicit_name:false,annotation:annotation.map(String::from),sql_type:None, nullable:None,
            primary_key:false,default:None,server_default:None,foreign_key:None,converter:None};
        let mut seen=BTreeSet::new();
        for (i,arg) in parts(args)?.into_iter().enumerate() {
            if let Some(body)=call(arg,"ForeignKey") {
                let params=parts(body)?;
                let path=literal(params.first().ok_or(Error::Invalid)?)?;
                let (table,column)=path.split_once('.').ok_or(Error::Unsupported)?;
                if field.foreign_key.replace((physical(table)?,physical(column)?)).is_some() {
                    return Err(Error::Conflict);
                }
            } else if i==0 && arg.starts_with(['\'','"']) {
                field.physical=physical(literal(arg)?)?;
                field.explicit_name=true;
            } else if let Some((name,value))=arg.split_once('=').filter(|(k,_)|!k.contains('(')) {
                let name=name.trim();
                let value=value.trim();
                if !seen.insert(name) || value.is_empty() {return Err(Error::Invalid);}
                match name {
                    "name" if !field.explicit_name => {
                        field.physical=physical(literal(value)?)?;
                        field.explicit_name=true;
                    }
                    "nullable"=>field.nullable=Some(boolean(value)?),
                    "primary_key"=>field.primary_key=boolean(value)?,
                    "default"=>field.default=Some(value.into()),
                    "server_default"=>field.server_default=Some(value.into()),
                    "index"|"unique"|"autoincrement"|"comment"|"onupdate" => {}
                    _=>return Err(Error::Unsupported),
                }
            } else {
                let name=ident(arg.split_once('(').map_or(arg,|(head,_)|head))?;
                if field.sql_type.replace(arg.to_owned()).is_some() {return Err(Error::Conflict);}
                field.converter=self.converter(name)?;
            }
        }
        if field.nullable.is_none() {
            if field.primary_key {field.nullable=Some(false);}
            else if let Some(inner)=annotation.and_then(|t|t.strip_prefix("Mapped[")?.strip_suffix(']')) {
                let t=inner.trim();
                if t.starts_with("Optional[") || t.split('|').any(|s|s.trim()=="None") {
                    field.nullable=Some(true);
                } else if ident(t).is_ok() {
                    field.nullable=Some(false);
                }
            }
        }
        Ok(field)
    }

    fn expand(&self, owner:&str, entity:&mut Entity, visited:&mut BTreeSet<String>,
        depth:usize) -> Result<()> {
        if owner=="object" {return Ok(());}
        if self.root.contains(owner) {
            visited.insert(owner.into());
            return Ok(());
        }
        if depth>=32 || visited.len()>=256 {return Err(Error::Limit);}
        if !visited.insert(owner.into()) {return Err(Error::Conflict);}
        let class=self.classes.get(owner).ok_or(Error::Missing)?;
        if depth>0 {entity.bases.push(self.source(class.head.clone()));}
        for base in &class.bases {self.expand(ident(base)?,entity,visited,depth+1)?;}
        for (line,span) in &class.body {
            let line=*line;
            if line=="pass" || line.starts_with("def ") {continue;}
            if line.starts_with('@') {return Err(Error::Unsupported);}
            let (lhs,rhs)=line.split_once('=').map_or((line,""),|(l,r)|(l.trim(),r.trim()));
            match lhs {
                "__tablename__"=>{
                    if depth>0 || !entity.table.is_empty() {return Err(Error::Unsupported);}
                    entity.table=physical(literal(rhs)?)?;
                    entity.declaration=self.source(span.clone());
                    continue;
                }
                "__abstract__" if depth>0 && rhs=="True"=>continue,
                _=>{}
            }
            let (key,annotation)=lhs.split_once(':').map_or((lhs,None),|(k,t)|(k.trim(),Some(t.trim())));
            let key=ident(key)?;
            if entity.fields.contains_key(key) || entity.embedded.contains_key(key) {return Err(Error::Conflict);}
            if let Some(body)=call(rhs,"composite") {
                let args=parts(body)?;
                let [class,keys @ ..]=args.as_slice() else {return Err(Error::Invalid)};
                if keys.is_empty() {return Err(Error::Missing);}
                let fields=keys.iter().map(|key|{
                    let attr=if key.starts_with(['"','\'']) {literal(key)?} else {*key};
                    Ok(ident(attr)?.to_owned())
                }).collect::<Result<Vec<_>>>()?;
                entity.embedded.insert(key.into(),Embedded{
                    declaration:self.source(span.clone()),class:ident(class)?.into(),fields
                });
                continue;
            }
            let body=if rhs.is_empty() && annotation.is_some_and(|t|t.starts_with("Mapped[")) {
                ""
            } else {
                call(rhs,"mapped_column").or_else(||call(rhs,"Column")).ok_or(Error::Unsupported)?
            };
            let field=self.field(owner,key,annotation,span.clone(),body)?;
            entity.fields.insert(key.into(),field);
            if entity.fields.len()+entity.embedded.len()>2048 {return Err(Error::Limit);}
        }
        Ok(())
    }
}

/// Accept only the independently authorized result of the named SQLite
/// catalog operation. A zero-row response does not prove table absence.
pub fn capture(connection:&Connection, table:&str, report:&Report, authorize:impl FnOnce(&Report)->bool) -> Result<Observation> {
    if !authorize(report) || !matches!(&report.header().kind,Kind::Event(_)) {
        return Err(Error::Unauthorized);
    }
    if report.excerpt().len()>2*1024*1024 {return Err(Error::Limit);}
    let input:Capture=serde_json::from_slice(report.excerpt()).map_err(|_|Error::Invalid)?;
    if input.catalog!=connection.catalog || input.deployment!=connection.deployment
        || input.namespace!=connection.namespace || physical(&input.table)?!=physical(table)? {
        return Err(Error::Unauthorized);
    }
    let mut columns=BTreeMap::new();
    for (index,col) in input.table_xinfo.into_iter().enumerate() {
        if col.cid!=index || col.notnull>1 || col.hidden>3 || col.pk>2048
            || columns.insert(physical(&col.name)?,col).is_some() {return Err(Error::Invalid);}
    }
    Ok(Observation{catalog:input.catalog,deployment:input.deployment,table:physical(table)?,report:report.clone(),columns})
}

impl<'a> History<'a> {
    /// The selected class is scoped by the same frozen tree and data source.
    /// Absence of an observation never falls back to a synthetic catalog.
    pub fn entity<'b>(&'b self, selected:&Selection<'_>, observation:Option<&Report>,
        authorize:impl FnOnce(&Report)->bool) -> Result<Mapping<'b>>
    {
        let model=expected(self.frozen,&self.connection,selected)?;
        let observed=observation.map(|r|capture(&self.connection,&model.table,r,authorize)).transpose()?;
        Ok(Mapping{expected:model,plan:self,observed})
    }
}

/// Inspect expectations even when there is no migration plan or catalog.
pub fn expected(frozen:&Frozen,connection:&Connection,selected:&Selection<'_>) -> Result<Entity> {
        if selected.deployment!=connection.deployment || selected.catalog!=connection.catalog ||
            frozen.content_id()!=Some(connection.snapshot.as_str()) {
            return Err(Error::Unauthorized);
        }
        if selected.path.len()>4096 {return Err(Error::Limit);}
        let text=bytes(frozen,selected.path)?;
        let module=Module::parse(selected.path,text)?;
        let class=ident(selected.class)?;
        let head=module.classes.get(class).ok_or(Error::Missing)?.head.clone();
        let mut model=Entity{deployment:selected.deployment,catalog:selected.catalog,
            class_definition:module.source(head.clone()),
            revision:frozen.revision.as_ref().ok_or(Error::Missing)?.commit.clone(),
            class:class.into(),table:String::new(),declaration:module.source(head),
            bases:Vec::new(),fields:BTreeMap::new(),embedded:BTreeMap::new()};
        let mut visited=BTreeSet::new();
        module.expand(class,&mut model,&mut visited,0)?;
        if !module.root.iter().any(|root|visited.contains(*root))
            || model.table.is_empty() || model.fields.is_empty() {return Err(Error::Missing);}
        let mut names=BTreeSet::new();
        for field in model.fields.values() {
            if !names.insert(&field.physical) {return Err(Error::Conflict);}
        }
        for group in model.embedded.values() {
            if group.fields.iter().any(|key|!model.fields.contains_key(key)) {return Err(Error::Missing);}
        }
        Ok(model)
}
