//! S13 SQLite declaration contracts. Check plans, not whether a SQLite
//! engine would coerce a particular value or preserve rows across migrations.
use super::{Catalog, Error, Frozen, History, Input, Report, Result, Source, Item,
    entities::{self, Entity, Selection}, identifier, lex,
    queries::{self, Access, Branch, Role}};
use std::{collections::BTreeSet, ops::Range};

pub struct Program<'a> {
    pub frozen: &'a Frozen,
    pub input: Input<'a>,
    pub models: &'a [Selection<'a>],
    pub failure: Option<&'a Report>,
}

#[derive(Debug,Clone,Copy,Eq,PartialEq)]
pub enum Side { Old, New }

#[derive(Debug,Clone,Copy,Eq,PartialEq)]
pub enum Issue {
    Binding(Error), MissingRequired, Type, Length, Precision, Nullability,
    Default, PrimaryKey, ForeignKey, ResultShape, PositionalWrite, Unknown(Error),
}

#[derive(Debug)]
pub struct Finding {
    pub program: Side,
    pub structure: Side,
    pub prefix: usize,
    pub migration: Option<Source>,
    pub execution: Source,
    pub caller: Option<Source>,
    pub branch: Option<usize>,
    pub sql_span: Option<Range<usize>>,
    pub table: Option<String>,
    pub column: Option<String>,
    pub role: Option<Role>,
    pub issue: Issue,
}

#[derive(Debug,Clone,Copy,Eq,PartialEq)]
pub enum Verdict { PlanCompatible, Conflict, Unresolved }

#[derive(Debug)]
pub struct Check {
    pub program: Side,
    pub structure: Side,
    pub prefix: usize,
    pub transaction_local: bool,
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
}

pub struct Matrix {
    pub checks: Vec<Check>,
}

impl Matrix {
    /// A deployment may start at a nonempty baseline. Earlier empty catalogs
    /// must not mask the first breaking upgrade after that installation.
    pub fn shortest_failure(&self, program:Side, structure:Side, since:usize) -> Option<&Check> {
        self.checks.iter().filter(|x| x.program==program && x.structure==structure
            && !x.transaction_local && x.prefix>=since && x.verdict==Verdict::Conflict).min_by_key(|x|x.prefix)
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
enum Ty { Int, Real, Bool, Text(Option<u32>), Numeric(Option<(u32,u32)>), Blob }

fn ty(s:&str) -> Result<Ty> {
    let raw=s.trim().to_ascii_lowercase();
    let (base,params)=match raw.split_once('(') {
        Some((b,p))=>(b.trim(),p.strip_suffix(')').ok_or(Error::Unsupported)?.trim()),
        None=>(raw.as_str(),""),
    };
    let num=|v:&str| v.trim().parse::<u32>().map_err(|_|Error::Unsupported);
    match base {
        "string"|"varchar"|"char"|"text"|"str" => {
            let length=if params.is_empty(){None}else{Some(num(params)?)};
            if length==Some(0) {return Err(Error::Unsupported);}
            Ok(Ty::Text(length))
        }
        "numeric"|"decimal" => {
            if params.is_empty() {return Ok(Ty::Numeric(None));}
            let (p,s)=params.split_once(',').unwrap_or((params,"0"));
            let (p,s)=(num(p)?,num(s)?);
            if p==0 || s>p {return Err(Error::Unsupported);}
            Ok(Ty::Numeric(Some((p,s))))
        }
        _ if !params.is_empty()=>Err(Error::Unsupported),
        "int"|"integer"|"bigint"|"biginteger"=>Ok(Ty::Int),
        "float"|"real"|"double"=>Ok(Ty::Real),
        "bool"|"boolean"=>Ok(Ty::Bool),
        "blob"|"bytes"|"largebinary"=>Ok(Ty::Blob),
        _=>Err(Error::Unsupported),
    }
}

fn flow(src:Ty,dst:Ty) -> Option<Issue> {
    match (src,dst) {
        (a,b) if a==b=>None,
        (Ty::Text(_),Ty::Text(None)) | (Ty::Numeric(_),Ty::Numeric(None))=>None,
        (Ty::Text(Some(a)),Ty::Text(Some(b))) if a<=b=>None,
        (Ty::Text(_),Ty::Text(_))=>Some(Issue::Length),
        (Ty::Numeric(Some((p,s))),Ty::Numeric(Some((q,t)))) if s<=t && p-s<=q-t=>None,
        (Ty::Numeric(_),Ty::Numeric(_))=>Some(Issue::Precision),
        _=>Some(Issue::Type),
    }
}

struct Contract {
    ty: Ty,
    nullable: bool,
    default: Option<String>,
    primary: bool,
    foreign: Option<(String,String)>,
    rowid: bool,
}

fn declaration(frozen:&Frozen,source:&Source) -> Result<Contract> {
    let Some(Item::File{bytes,..})=frozen.files.get(source.path.as_bytes()) else {return Err(Error::Missing)};
    if source.span.len()>16384 {return Err(Error::Limit);}
    let text=std::str::from_utf8(bytes.get(source.span.clone()).ok_or(Error::Invalid)?)
        .map_err(|_|Error::Invalid)?;
    let tokens=lex(text)?;
    let mut i=2;
    if tokens.get(i).is_some_and(|t|t.raw=="(") {
        i+=tokens[i..].iter().position(|t|t.raw==")").ok_or(Error::Unsupported)?+1;
    }
    let name=tokens.get(1).ok_or(Error::Unsupported)?;
    let storage=ty(&text[name.start..tokens[i-1].end])?;
    let mut out=Contract{ty:storage,nullable:true,default:None,primary:false,foreign:None,rowid:false};
    let mut explicit=false;
    while i<tokens.len() {
        let word=|n:usize|tokens.get(i+n).map(|t|t.raw).ok_or(Error::Unsupported);
        match word(0)?.to_ascii_lowercase().as_str() {
            "primary" if !out.primary && word(1)?.eq_ignore_ascii_case("key")=>{
                out.primary=true;
                out.rowid=name.raw.eq_ignore_ascii_case("integer");
                i+=2;
            }
            "autoincrement" if out.rowid=>i+=1,
            "not" if !explicit && word(1)?.eq_ignore_ascii_case("null")=>{
                explicit=true;
                out.nullable=false;
                i+=2;
            }
            "null" if !explicit=>{explicit=true;i+=1;}
            "default" if out.default.is_none()=>{
                out.default=Some(word(1)?.to_owned());
                i+=2;
            }
            "references" if out.foreign.is_none() && word(2)?=="(" && word(4)?==")"=>{
                out.foreign=Some((identifier(word(1)?)?,identifier(word(3)?)?));
                i+=5;
            }
            _=>return Err(Error::Unsupported),
        }
    }
    if out.rowid {out.nullable=false;}
    Ok(out)
}

struct Site<'a> {
    history:&'a History<'a>,
    original:&'a History<'a>,
    execution:&'a Source,
    caller:Option<&'a Source>,
    branch:Option<usize>,
}

impl Check {
    fn issue(&mut self, at:&Site<'_>, issue:Issue, access:Option<&Access>) -> Result<&mut Finding> {
        if self.findings.len()>=512 {return Err(Error::Limit);}
        self.verdict=match issue {
            Issue::Unknown(_) if self.verdict!=Verdict::Conflict=>Verdict::Unresolved,
            _=>Verdict::Conflict,
        };
        self.findings.push(Finding{
            program:self.program,structure:self.structure,prefix:self.prefix,
            migration:self.prefix.checked_sub(1).map(|i|at.history.steps[i].source.clone()),
            execution:at.execution.clone(),caller:at.caller.cloned(),branch:at.branch,
            sql_span:access.map(|x|x.span.clone()),table:access.map(|x|x.table.clone()),
            column:access.map(|x|x.column.clone()),role:access.map(|x|x.role),issue,
        });
        self.findings.last_mut().ok_or(Error::Invalid)
    }

    fn inspect(&mut self,at:&Site<'_>,catalog:&Catalog,entities:&[Entity],branch:&Branch,
        budget:&mut usize) -> Result<()>
    {
        let bound=queries::rebind(branch,catalog,entities,budget)?;
        let accesses=match bound.accesses {
            Ok(a)=>a,
            Err(Error::Limit)=>return Err(Error::Limit),
            Err(e)=>{
                let issue=if e==Error::Conflict && bound.positional && branch.accesses.is_ok() {Issue::PositionalWrite}
                    else if matches!(e,Error::Missing|Error::Conflict) {Issue::Binding(e)}
                    else {Issue::Unknown(e)};
                let f=self.issue(at,issue,None)?;
                if let Some((table,column,range))=bound.failure {
                    f.table=table;
                    f.column=(!column.is_empty()).then_some(column);
                    f.sql_span=Some(range);
                }
                return Ok(());
            }
        };
        fn shape(list:&[Access],role:Role) -> Vec<(&String,&String,&Option<String>)> {
            list.iter().filter(|a|a.role==role).map(|a|(&a.table,&a.column,&a.result_label)).collect()
        }
        if let Ok(baseline)=&branch.accesses {
            for role in [Role::Projection,Role::Write] {
                if role==Role::Write && !bound.positional {continue;}
                let before=shape(baseline,role);
                let after=shape(&accesses,role);
                if before!=after {
                    let index=before.iter().zip(&after).position(|(a,b)|a!=b)
                        .unwrap_or(before.len().min(after.len()));
                    let hit=accesses.iter().filter(|a|a.role==role).nth(index)
                        .or_else(||baseline.iter().filter(|a|a.role==role).nth(index));
                    self.issue(at,if role==Role::Write {Issue::PositionalWrite}else{Issue::ResultShape},hit)?;
                }
            }
        } else {
            self.issue(at,Issue::Unknown(Error::Missing),None)?;
        }

        let mut written=BTreeSet::new();
        for (index,a) in accesses.iter().enumerate() {
            let table=catalog.get(&a.table).ok_or(Error::Missing)?;
            let column=table.columns.iter().find(|c|c.name==a.column).ok_or(Error::Missing)?;
            if a.role==Role::Write && !written.insert(&a.column) {
                self.issue(at,Issue::Binding(Error::Conflict),Some(a))?;
            }
            let spec=match declaration(at.history.frozen,&column.declaration) {
                Ok(spec)=>spec,
                Err(e)=>{self.issue(at,Issue::Unknown(e),Some(a))?;continue;}
            };
            let mut flag=|issue| self.issue(at,issue,Some(a)).map(|_|());
            if let Some(base)=branch.accesses.as_ref().ok().and_then(|v|v.get(index))
                .filter(|x|x.role==a.role && x.table==a.table && x.column==a.column && x.alias==a.alias)
            {
                match declaration(at.original.frozen,&base.declaration) {
                    Ok(expected)=>{
                        if a.role==Role::Projection {
                            if let Some(issue)=flow(spec.ty,expected.ty) {flag(issue)?;}
                            if spec.nullable && !expected.nullable && !a.outer_nullable {flag(Issue::Nullability)?;}
                        }
                        if a.role==Role::Write {
                            if let Some(issue)=flow(expected.ty,spec.ty) {flag(issue)?;}
                            if !spec.nullable && expected.nullable && !spec.rowid {flag(Issue::Nullability)?;}
                        }
                        if expected.primary!=spec.primary {flag(Issue::PrimaryKey)?;}
                        if expected.foreign!=spec.foreign {flag(Issue::ForeignKey)?;}
                    }
                    Err(e)=>flag(Issue::Unknown(e))?,
                }
            }
            if let Some((table,key))=&spec.foreign {
                match catalog.get(table).and_then(|t|t.columns.iter().find(|c| &c.name==key)) {
                    None=>flag(Issue::ForeignKey)?,
                    Some(parent)=>match declaration(at.history.frozen,&parent.declaration) {
                        Ok(p) if p.primary && p.ty==spec.ty=>{},
                        Ok(_)=>flag(Issue::ForeignKey)?,
                        Err(e)=>flag(Issue::Unknown(e))?,
                    }
                }
            }
            for link in &a.fields {
                let field=entities.iter().filter_map(|e|e.fields.get(&link.name))
                    .find(|f|f.declaration==link.source).ok_or(Error::Missing)?;
                if field.primary_key!=spec.primary {flag(Issue::PrimaryKey)?;}
                if field.foreign_key!=spec.foreign {flag(Issue::ForeignKey)?;}
                if let Some(default)=&field.server_default {
                    let value=super::literal(default).unwrap_or(default);
                    if spec.default.as_deref().is_none_or(|d| super::literal(d).unwrap_or(d)!=value) {
                        flag(Issue::Default)?;
                    }
                }
                let writes=a.role==Role::Write;
                if let Some(nullable)=field.nullable {
                    if (writes && nullable && !spec.nullable && !spec.rowid)
                        || (a.role==Role::Projection && !nullable && (spec.nullable||a.outer_nullable))
                    {flag(Issue::Nullability)?;}
                } else if writes || a.role==Role::Projection {flag(Issue::Unknown(Error::Missing))?;}
                let model=field.converter.as_ref().map(|c| c.storage_type.as_str()).or(field.sql_type.as_deref());
                match model.ok_or(Error::Missing).and_then(ty) {
                    Ok(t)=>{
                        let issue=if writes {flow(t,spec.ty)} else {flow(spec.ty,t)};
                        if let Some(issue)=issue {flag(issue)?;}
                    }
                    Err(e)=>flag(Issue::Unknown(e))?,
                }
            }
            if a.role==Role::Write || a.parameter.is_some() {
                let raw=a.literal.as_ref().and_then(|r|branch.sql.get(r.clone()));
                let parameter=a.parameter.and_then(|i|branch.parameters.get(i)).and_then(|p|p.ty.as_deref());
                let null=raw.is_some_and(|s|s.eq_ignore_ascii_case("null")) || parameter==Some("None");
                if null {
                    if !spec.nullable && !spec.rowid {flag(Issue::Nullability)?;}
                } else {
                    let actual=match raw {
                        Some(s) if s.starts_with('\'')=>Ty::Text(Some(s[1..s.len()-1].replace("''","'").chars().count() as u32)),
                        Some(s) if s.parse::<i64>().is_ok()=>Ty::Int,
                        Some(s) if ["true","false"].iter().any(|b|s.eq_ignore_ascii_case(b))=>Ty::Bool,
                        _=>match parameter.ok_or(Error::Missing).and_then(ty) {
                            Ok(t)=>t,Err(e)=>{flag(Issue::Unknown(e))?;continue;}
                        },
                    };
                    if matches!((actual,spec.ty),(Ty::Text(None),Ty::Text(Some(_))) |
                        (Ty::Numeric(None),Ty::Numeric(Some(_)))) {
                        flag(Issue::Unknown(Error::Missing))?;
                    } else if let Some(issue)=flow(actual,spec.ty) {flag(issue)?;}
                }
            }
        }
        if bound.insert {
            let first=accesses.first().ok_or(Error::Invalid)?;
            for col in &catalog[&first.table].columns {
                if written.contains(&col.name) {continue;}
                let issue=match declaration(at.history.frozen,&col.declaration) {
                    Ok(spec) if !spec.nullable && !spec.rowid &&
                        spec.default.as_deref().is_none_or(|d| d.eq_ignore_ascii_case("null"))=>Issue::MissingRequired,
                    Ok(spec)=>{
                        let Some(previous)=at.original.state.committed.get(&first.table)
                            .and_then(|table|table.columns.iter().find(|c| c.name==col.name)) else {continue};
                        match declaration(at.original.frozen,&previous.declaration) {
                            Ok(old) if old.default!=spec.default=>Issue::Default,
                            Ok(_)=>continue,
                            Err(e)=>Issue::Unknown(e),
                        }
                    }
                    Err(e)=>Issue::Unknown(e),
                };
                let f=self.issue(at,issue,None)?;
                f.table=Some(first.table.clone());
                f.column=Some(col.name.clone());
                f.role=Some(Role::Write);
            }
        }
        Ok(())
    }
}

/// Rebuild each program from its own frozen sources. Bind both against
/// every external (committed) and internal (transaction-local) prefix.
/// The latter is a separate conditional case, not a claim that the
/// application shares the migration connection.
pub fn verify(old:&Program<'_>,new:&Program<'_>,authorize:impl Fn(&Report)->bool) -> Result<Matrix> {
    let a=super::replay(old.frozen,&old.input,old.failure,&authorize)?;
    let b=super::replay(new.frozen,&new.input,new.failure,&authorize)?;
    if a.connection.dialect!="sqlite" || b.connection.dialect!="sqlite"
        || a.connection.deployment!=b.connection.deployment || a.connection.catalog!=b.connection.catalog
    { return Err(Error::Unauthorized); }
    let histories=[(Side::Old,&a),(Side::New,&b)];
    let mut checks=Vec::new();
    let mut budget=65536usize;
    let mut byte_budget=32*1024*1024usize;
    let mut remaining_findings=4096usize;
    let empty=Catalog::new();
    for ((program,source),app) in histories.into_iter().zip([old,new]) {
        let slice=source.queries(source.steps.len(),app.models)?;
        let models=app.models.iter().map(|m|entities::expected(app.frozen,&source.connection,m))
            .collect::<Result<Vec<_>>>()?;
        for (structure,history) in histories {
            for prefix in 0..=history.steps.len() {
                let state=prefix.checked_sub(1).map(|i|&history.steps[i].after);
                let committed=state.map_or(&empty,|s|s.committed.as_ref());
                for (transaction_local,catalog) in std::iter::once((false,committed))
                    .chain(state.and_then(|s|s.pending.as_deref()).map(|s|(true,s)))
                {
                    if checks.len()>=32768 {return Err(Error::Limit);}
                    let mut check=Check{program,structure,prefix,transaction_local,
                        verdict:Verdict::PlanCompatible,findings:Vec::new()};
                    if slice.queries.is_empty() || !slice.unresolved.is_empty() {
                        let at=Site{history,original:source,execution:slice.unresolved.first().unwrap_or(&source.connection.factory),
                            caller:None,branch:None};
                        check.issue(&at,Issue::Unknown(Error::Missing),None)?;
                    }
                    if prefix==history.steps.len() && history.failure.is_some() && history.failure_record.is_none() {
                        let at=Site{history,original:source,execution:&source.connection.factory,caller:None,branch:None};
                        check.issue(&at,Issue::Unknown(Error::Unsupported),None)?;
                    }
                    for q in &slice.queries {
                        let mut at=Site{history,original:source,execution:&q.execution,caller:q.caller.as_ref(),branch:None};
                        match &q.branches {
                            Ok(branches) if !branches.is_empty()=>for (index,branch) in branches.iter().enumerate() {
                                at.branch=Some(index);
                                byte_budget=byte_budget.checked_sub(branch.sql.len()+256).ok_or(Error::Limit)?;
                                match check.inspect(&at,catalog,&models,branch,&mut budget) {
                                    Ok(())=>{},
                                    Err(Error::Limit)=>return Err(Error::Limit),
                                    Err(error)=>{check.issue(&at,Issue::Unknown(error),None)?;}
                                }
                            }
                            Err(e)=>{check.issue(&at,Issue::Unknown(*e),None)?;}
                            _=>{check.issue(&at,Issue::Unknown(Error::Missing),None)?;}
                        }
                    }
                    remaining_findings=remaining_findings.checked_sub(check.findings.len()).ok_or(Error::Limit)?;
                    checks.push(check);
                }
            }
        }
    }
    Ok(Matrix{checks})
}
