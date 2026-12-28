//! S13 query slicing. One result contains one guarded rendering at one
//! committed migration prefix. Never interpolate bound values into SQL.
use super::{Catalog, Error, History, Id, Result, Source, Token, bytes, identifier, lex, literal};
use super::entities::{Entity, Selection, expected};
use std::{collections::{BTreeMap,BTreeSet}, ops::Range};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Role { Projection, Join, Predicate, Write, Delete }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub ty: Option<String>,
    pub source: Source,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Field {
    pub entity: String,
    pub name: String,
    pub source: Source,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Access {
    pub role: Role,
    pub table: String,
    pub table_generation: u64,
    pub alias: String,
    pub column: String,
    pub column_generation: u64,
    pub declaration: Source,
    pub fields: Vec<Field>,
    /// Half-open offset in this branch's rendering.
    pub span: Range<usize>,
    pub result_label: Option<String>,
    pub parameter: Option<usize>,
    pub literal: Option<Range<usize>>,
    pub outer_nullable: bool,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Branch {
    pub sql: String,
    /// Entire lookup scope, including joined tables that supply no current column.
    pub relations: BTreeSet<String>,
    pub conditions: BTreeMap<String,bool>,
    pub definitions: Vec<Source>,
    pub parameters: Vec<Parameter>,
    pub accesses: Result<Vec<Access>>,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Query {
    pub caller: Option<Source>,
    pub execution: Source,
    pub branches: Result<Vec<Branch>>,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Slice {
    pub deployment: Id,
    pub catalog: Id,
    pub snapshot: String,
    /// Number of replay steps (including transaction boundaries).
    pub prefix: usize,
    pub queries: Vec<Query>,
    pub unresolved: Vec<Source>,
}

struct Relation {
    name: String,
    alias: String,
    nullable: bool,
}

struct Reference {
    qualifier: Option<String>,
    name: String,
    span: Range<usize>,
}

struct Sql<'a> {
    rest:&'a [Token<'a>],
    tables:&'a Catalog,
    entities:&'a [Entity],
    relations:Vec<Relation>,
    reads:Vec<Access>,
    params:usize,
    remaining:&'a mut usize,
    failure:Option<(Option<String>,String,Range<usize>)>,
    literal:Option<Range<usize>>,
}

impl Sql<'_> {
    fn take(&mut self,s:&str) -> bool {
        if self.rest.first().is_none_or(|t|!t.raw.eq_ignore_ascii_case(s)) {return false;}
        self.rest=&self.rest[1..];
        true
    }
    fn require(&mut self,s:&str) -> Result<()> {
        if self.take(s) {Ok(())} else {Err(Error::Unsupported)}
    }
    fn name(&mut self) -> Result<String> {
        let (t,rest)=self.rest.split_first().ok_or(Error::Invalid)?;
        self.rest=rest;
        identifier(t.raw)
    }
    fn alias(&mut self) -> Result<Option<String>> {
        if self.take("as") {return self.name().map(Some);}
        if let Some(t)=self.rest.first() {
            if identifier(t.raw).is_ok() && !["from","join","on","inner","left","right","cross","outer",
                "where","set","values","order","group","limit","returning","union","using"]
                .iter().any(|k| t.raw.eq_ignore_ascii_case(k)) {
                return self.name().map(Some);
            }
        }
        Ok(None)
    }
    fn relation(&mut self) -> Result<Range<usize>> {
        let first=self.rest.first().ok_or(Error::Invalid)?;
        let start=first.start;
        let mut end=first.end;
        let mut name=self.name()?;
        if self.take(".") {
            if name!="main" { return Err(Error::Unsupported); }
            end=self.rest.first().ok_or(Error::Invalid)?.end;
            name=self.name()?;
        }
        if !self.tables.contains_key(&name) {
            self.failure=Some((Some(name),String::new(),start..end));
            return Err(Error::Missing);
        }
        let alias=self.alias()?.unwrap_or_else(||name.clone());
        if self.relations.iter().any(|r|r.alias==alias) {return Err(Error::Conflict);}
        self.relations.push(Relation{name,alias,nullable:false});
        Ok(start..end)
    }
    fn reference(&mut self) -> Result<Reference> {
        let first=self.rest.first().ok_or(Error::Invalid)?;
        let start=first.start;
        let mut end=first.end;
        let mut name=if self.take("*") {"*".to_owned()} else {self.name()?};
        let qualifier=if self.take(".") {
            end=self.rest.first().ok_or(Error::Invalid)?.end;
            let col=if self.take("*") {"*".to_owned()} else {self.name()?};
            Some(std::mem::replace(&mut name,col))
        } else {None};
        Ok(Reference{qualifier,name,span:start..end})
    }

    fn bind(&mut self,r:Reference,role:Role,label:Option<String>,parameter:Option<usize>) -> Result<()> {
        let literal=self.literal.take();
        let table=self.relations.iter().find(|rel| r.qualifier.as_ref().map_or(
            self.relations.len()==1, |q|q==&rel.alias)).map(|rel|rel.name.clone());
        self.failure=Some((table,r.name.clone(),r.span.clone()));
        let wildcard=r.name=="*";
        if wildcard && (label.is_some() || !matches!(role,Role::Projection|Role::Delete)) {
            return Err(Error::Unsupported);
        }
        let mut seen=false;
        for rel in &self.relations {
            if r.qualifier.as_ref().is_some_and(|q|q!=&rel.alias) {continue;}
            let table=self.tables.get(&rel.name).ok_or(Error::Missing)?;
            for column in &table.columns {
                if !wildcard && column.name!=r.name {continue;}
                if seen && !wildcard {return Err(Error::Conflict);}
                seen=true;
                *self.remaining=self.remaining.checked_sub(1).ok_or(Error::Limit)?;
                let mut fields=Vec::new();
                for entity in self.entities.iter().filter(|e|e.table==rel.name) {
                    for (key,field) in &entity.fields {
                        if field.physical==column.name {
                            fields.push(Field{entity:entity.class.clone(),name:key.clone(),source:field.declaration.clone()});
                        }
                    }
                }
                self.reads.push(Access{role,table:rel.name.clone(),table_generation:table.generation,
                    alias:rel.alias.clone(),column:column.name.clone(),column_generation:column.generation,
                    declaration:column.declaration.clone(),fields,span:r.span.clone(),
                    result_label:(role==Role::Projection).then(||label.clone().unwrap_or_else(||column.name.clone())),
                    parameter,literal:literal.clone(),outer_nullable:rel.nullable});
            }
        }
        if !seen {return Err(Error::Missing);}
        self.failure=None;
        Ok(())
    }

    fn value(&mut self, role:Role) -> Result<Option<usize>> {
        if self.take("?") {
            self.params+=1;
            return Ok(Some(self.params-1));
        }
        let t=self.rest.first().ok_or(Error::Invalid)?.raw;
        if t.starts_with('\'') || t.bytes().all(|b|b.is_ascii_digit()) ||
            ["null","true","false"].iter().any(|v|t.eq_ignore_ascii_case(v)) {
            self.literal=Some(self.rest[0].start..self.rest[0].end);
            self.rest=&self.rest[1..];
            return Ok(None);
        }
        if role==Role::Join || role==Role::Predicate {
            let column=self.reference()?;
            self.bind(column,role,None,None)?;
            return Ok(None);
        }
        Err(Error::Unsupported)
    }

    fn conditions(&mut self,role:Role) -> Result<()> {
        loop {
            let field=self.reference()?;
            if self.take("is") {self.take("not");}
            else if self.take("<") {
                if !self.take("=") {self.take(">");}
            } else if self.take(">") {self.take("=");}
            else if self.take("!") {self.require("=")?;}
            else {self.require("=")?;}
            let parameter=self.value(role)?;
            self.bind(field,role,None,parameter)?;
            if !self.take("and") && !self.take("or") {return Ok(());}
        }
    }

    fn select(&mut self) -> Result<()> {
        self.take("distinct");
        let mut projection=Vec::new();
        loop {
            projection.push((self.reference()?,self.alias()?));
            if !self.take(",") {break;}
        }
        self.require("from")?;
        self.relation()?;
        loop {
            let outer=self.take("left");
            if outer {self.take("outer");self.require("join")?;}
            else if self.take("inner") {self.require("join")?;}
            else if !self.take("join") {break;}
            self.relation()?;
            self.relations.last_mut().ok_or(Error::Invalid)?.nullable=outer;
            self.require("on")?;
            self.conditions(Role::Join)?;
        }
        for (field,label) in projection {self.bind(field,Role::Projection,label,None)?;}
        Ok(())
    }

    fn insert(&mut self) -> Result<()> {
        self.require("into")?;
        let span=self.relation()?;
        let mut fields=Vec::new();
        if self.take("(") {
            loop {
                fields.push(self.reference()?);
                if !self.take(",") {break;}
            }
            self.require(")")?;
        } else {
            let table=self.tables.get(&self.relations[0].name).ok_or(Error::Missing)?;
            for col in &table.columns {
                fields.push(Reference{qualifier:None,name:col.name.clone(),span:span.clone()});
            }
        }
        self.require("values")?;
        self.require("(")?;
        let mut seen=BTreeSet::new();
        for (index,field) in fields.into_iter().enumerate() {
            self.failure=Some((Some(self.relations[0].name.clone()),field.name.clone(),field.span.clone()));
            if field.qualifier.is_some() || !seen.insert(field.name.clone()) {return Err(Error::Conflict);}
            if self.rest.first().is_some_and(|t| t.raw==")") {return Err(Error::Conflict);}
            if index>0 {self.require(",")?;}
            let parameter=self.value(Role::Write)?;
            self.bind(field,Role::Write,None,parameter)?;
        }
        if self.rest.first().is_some_and(|t|t.raw==",") {
            self.failure=Some((Some(self.relations[0].name.clone()),String::new(),span));
            return Err(Error::Conflict);
        }
        self.require(")")
    }

    fn parse(&mut self,count:usize) -> Result<Vec<Access>> {
        if self.take("insert") {self.insert()?;}
        else {
            if self.take("select") {self.select()?;}
            else if self.take("update") {
                self.relation()?;
                self.require("set")?;
                loop {
                    let field=self.reference()?;
                    self.require("=")?;
                    let parameter=self.value(Role::Write)?;
                    self.bind(field,Role::Write,None,parameter)?;
                    if !self.take(",") {break;}
                }
            } else if self.take("delete") {
                self.require("from")?;
                let span=self.relation()?;
                self.bind(Reference{qualifier:None,name:"*".into(),span},Role::Delete,None,None)?;
            } else {return Err(Error::Unsupported);}
            if self.take("where") {self.conditions(Role::Predicate)?;}
        }
        self.take(";");
        if !self.rest.is_empty() || self.params!=count {return Err(Error::Unsupported);}
        Ok(std::mem::take(&mut self.reads))
    }
}

pub(super) struct Bound {
    pub relations: BTreeSet<String>,
    pub accesses: Result<Vec<Access>>,
    pub failure: Option<(Option<String>,String,Range<usize>)>,
    pub insert: bool,
    pub positional: bool,
}

pub(super) fn rebind(branch:&Branch, tables:&Catalog, entities:&[Entity], remaining:&mut usize)
    -> Result<Bound>
{
    let tokens=lex(&branch.sql)?;
    let insert=tokens.first().is_some_and(|t| t.raw.eq_ignore_ascii_case("insert"));
    let positional=insert && tokens.iter().take_while(|t| !t.raw.eq_ignore_ascii_case("values"))
        .all(|t| t.raw!="(");
    let mut parser=Sql{rest:&tokens,tables,entities,relations:Vec::new(),reads:Vec::new(),
        params:0,remaining,literal:None,failure:None};
    let accesses=parser.parse(branch.parameters.len());
    let relations=parser.relations.into_iter().map(|rel|rel.name).collect();
    Ok(Bound{accesses,failure:parser.failure,insert,positional,relations})
}

#[derive(Clone,Default)]
struct Rendering {
    sql:String,
    guard:BTreeMap<String,bool>,
    definitions:Vec<Source>,
}

type Options = Vec<Rendering>;

fn concat(left:Options,right:&Options) -> Result<Options> {
    let mut result=Vec::new();
    for a in left {
        for b in right {
            if b.guard.iter().any(|(k,v)|a.guard.get(k).is_some_and(|w|w!=v)) {continue;}
            if result.len()>=32 || a.sql.len()+b.sql.len()>16384
                || a.definitions.len()+b.definitions.len()>32 {return Err(Error::Limit);}
            let mut next=a.clone();
            next.sql.push_str(&b.sql);
            next.guard.extend(b.guard.clone());
            next.definitions.extend_from_slice(&b.definitions);
            result.push(next);
        }
    }
    if result.is_empty() {return Err(Error::Conflict);}
    Ok(result)
}

fn fixed(value:&str)->Options {
    vec![Rendering{sql:value.into(),..Rendering::default()}]
}

fn variable(s:&str) -> Result<&str> {
    if s.is_empty() || s.len()>128 || s.as_bytes()[0].is_ascii_digit()
        || !s.bytes().all(|c|c.is_ascii_alphanumeric() || c==b'_') {return Err(Error::Unsupported);}
    Ok(s)
}

#[derive(Default)]
struct Scope {
    caller:Option<Source>,
    values:BTreeMap<String,Options>,
    parameters:BTreeMap<String,Parameter>,
    cursors:BTreeSet<String>,
    blocked:bool,
}

impl Scope {
    fn expression(&self,expr:&str) -> Result<Options> {
        use super::entities::split_parts;
        if expr.len()>16384 {return Err(Error::Limit);}
        let mut composed=fixed("");
        for piece in split_parts(expr,'+')? {
            let part=if let Some(existing)=self.values.get(piece) {
                existing.clone()
            } else if let Ok(text)=literal(piece) {
                fixed(text)
            } else if let Some((separator,args))=piece.split_once(".join([") {
                let separator=literal(separator)?;
                let args=args.strip_suffix("])").ok_or(Error::Unsupported)?;
                let mut built=fixed("");
                for (n,arg) in super::entities::parts(args)?.into_iter().enumerate() {
                    if n>0 {built=concat(built,&fixed(separator))?;}
                    if let Ok(segment)=literal(arg) {
                        built=concat(built,&fixed(segment))?;
                    } else {
                        let choices=self.values.get(variable(arg)?).ok_or(Error::Missing)?;
                        built=concat(built,choices)?;
                    }
                }
                built
            } else if let Some(raw)=piece.strip_prefix('f').filter(|v|v.starts_with(['"','\''])) {
                let mut text=literal(raw)?;
                let mut expanded=fixed("");
                while let Some((before,tail))=text.split_once('{') {
                    let (name,after)=tail.split_once('}').ok_or(Error::Invalid)?;
                    let choices=self.values.get(variable(name)?).ok_or(Error::Missing)?;
                    // Interpolation is restricted to a finite identifier set.
                    // Arbitrary values must stay in positional parameters.
                    for choice in choices { variable(&choice.sql)?; }
                    expanded=concat(expanded,&fixed(before))?;
                    expanded=concat(expanded,choices)?;
                    text=after;
                }
                concat(expanded,&fixed(text))?
            } else if let Some((yes,tail))=piece.split_once(" if ") {
                let (key,no)=tail.split_once(" else ").ok_or(Error::Unsupported)?;
                let key=variable(key)?;
                let guard=self.parameters.get(key).ok_or(Error::Missing)?;
                if self.caller.as_ref()!=Some(&guard.source) {return Err(Error::Unsupported);}
                let mut choices=Vec::new();
                for (value,choice) in [(true,yes),(false,no)] {
                    let mut branch=Rendering{sql:literal(choice)?.into(),..Rendering::default()};
                    branch.guard.insert(key.to_owned(),value);
                    choices.push(branch);
                }
                choices
            } else {return Err(Error::Unsupported)};
            composed=concat(composed,&part)?;
        }
        Ok(composed)
    }

    fn parameter(&self,arg:&str,source:&Source) -> Result<Parameter> {
        if let Some(existing)=self.parameters.get(arg) {return Ok(existing.clone());}
        if let Some(choices)=self.values.get(arg) {
            let declaration=choices.first().and_then(|v|v.definitions.last()).ok_or(Error::Missing)?;
            return Ok(Parameter{ty:Some("str".into()),source:declaration.clone()});
        }
        let ty=if literal(arg).is_ok() {"str"} else if arg.parse::<i64>().is_ok() {"int"}
            else if matches!(arg,"True"|"False") {"bool"} else if arg=="None" {"None"}
            else if arg.parse::<f64>().is_ok_and(|v|v.is_finite()) {"float"}
            else {return Err(Error::Unsupported)};
        Ok(Parameter{ty:Some(ty.into()),source:source.clone()})
    }

    fn assign(&mut self,line:&str,receiver:&str,source:Source) -> Result<()> {
        let (lhs,rhs)=line.split_once('=').ok_or(Error::Unsupported)?;
        let append=lhs.ends_with('+');
        let name=variable(lhs.trim_end_matches('+').trim())?;
        if name==receiver || self.parameters.contains_key(name) || self.cursors.contains(name) {
            return Err(Error::Conflict);
        }
        let rhs=rhs.trim();
        if rhs==format!("{receiver}.cursor()") {
            if self.values.contains_key(name) {return Err(Error::Conflict);}
            self.cursors.insert(name.into());
            return Ok(());
        }
        if !append && !self.values.contains_key(name) && !self.values.contains_key(rhs) && literal(rhs).is_err() {
            if let Ok(param)=self.parameter(rhs,&source) {
                self.parameters.insert(name.into(),param);
                return Ok(());
            }
        }
        let mut choices=self.expression(rhs)?;
        if append {
            choices=concat(self.values.remove(name).ok_or(Error::Missing)?,&choices)?;
        } else if self.values.contains_key(name) {return Err(Error::Conflict);}
        for choice in &mut choices {choice.definitions.push(source.clone());}
        self.values.insert(name.into(),choices);
        Ok(())
    }

    fn execution(&self,line:&str,receiver:&str,source:&Source,tables:&Catalog,entities:&[Entity],
        remaining:&mut usize) -> Result<Vec<Branch>> {
        if self.blocked {return Err(Error::Unsupported);}
        let (head,tail)=line.split_once(".execute(").ok_or(Error::Unsupported)?;
        let object=head.strip_prefix("return ").unwrap_or(head);
        let object=if let Some((lhs,object))=object.split_once('=') {
            variable(lhs.trim())?;
            object.trim()
        } else {object};
        if object!=receiver && !self.cursors.contains(object) {return Err(Error::Unauthorized);}
        let body=tail.strip_suffix(".fetchone()").or_else(||tail.strip_suffix(".fetchall()")).unwrap_or(tail)
            .strip_suffix(')').ok_or(Error::Unsupported)?;
        let args=super::entities::parts(body)?;
        if args.is_empty() || args.len()>2 {return Err(Error::Unsupported);}
        let mut parameters=Vec::new();
        if let Some(params)=args.get(1) {
            let inner=params.strip_prefix('(').and_then(|s|s.strip_suffix(')'))
                .or_else(||params.strip_prefix('[').and_then(|s|s.strip_suffix(']'))).ok_or(Error::Unsupported)?;
            let values=super::entities::parts(inner)?;
            if params.starts_with('(') && values.len()==1 && !inner.trim_end().ends_with(',') {
                return Err(Error::Invalid);
            }
            for arg in values {parameters.push(self.parameter(arg,source)?);}
        }
        let mut branches=Vec::new();
        for rendering in self.expression(args[0])? {
            let mut relations=BTreeSet::new();
            let accesses=lex(&rendering.sql).and_then(|tokens|{
                let mut parser=Sql{rest:&tokens,tables,entities,relations:Vec::new(),reads:Vec::new(),params:0,remaining:&mut *remaining,
                    literal:None,failure:None};
                let accesses=parser.parse(parameters.len());
                relations=parser.relations.into_iter().map(|rel|rel.name).collect();
                accesses
            });
            branches.push(Branch{sql:rendering.sql,conditions:rendering.guard,relations,
                definitions:rendering.definitions,parameters:parameters.clone(),accesses});
        }
        Ok(branches)
    }
}

fn function(line:&str, source:&Source, receiver:&str) -> Result<Scope> {
    let (name,args)=line.strip_prefix("def ").and_then(|s|s.strip_suffix("):"))
        .and_then(|s|s.split_once('(')).ok_or(Error::Unsupported)?;
    if variable(name)?==receiver {return Err(Error::Conflict);}
    let mut scope=Scope{caller:Some(source.clone()),..Scope::default()};
    for arg in super::entities::parts(args)? {
        let (name,ty)=arg.split_once(':').map_or((arg,None),|(name,ty)|(name.trim(),Some(ty.trim().to_owned())));
        let key=variable(name)?;
        if key==receiver || scope.parameters.insert(key.to_owned(),Parameter{ty,source:source.clone()}).is_some() {
            return Err(Error::Conflict);
        }
    }
    Ok(scope)
}

impl History<'_> {
    /// Slice the selected connection's module, never an unrelated database
    /// with a matching table spelling. The caller chooses an actual replay
    /// prefix, not an arbitrary set of table/column records.
    pub fn queries(&self,prefix:usize,models:&[Selection<'_>]) -> Result<Slice> {
        if models.len()>16 {return Err(Error::Limit);}
        let empty=Catalog::new();
        let tables=if prefix==0 {&empty} else {
            let step=self.steps.get(prefix-1).ok_or(Error::Missing)?;
            &*step.after.committed
        };
        let entities=models.iter().map(|s|expected(self.frozen,&self.connection,s)).collect::<Result<Vec<_>>>()?;
        let factory=&self.connection.factory;
        let text=bytes(self.frozen,&factory.path)?;
        let line=text.get(factory.span.clone()).ok_or(Error::Invalid)?;
        let receiver=variable(line.split_once('=').ok_or(Error::Invalid)?.0.trim())?;
        let mut slice=Slice{deployment:self.connection.deployment,catalog:self.connection.catalog,
            snapshot:self.connection.snapshot.clone(),prefix,queries:Vec::new(),unresolved:Vec::new()};
        let mut scope=Scope::default();
        let mut in_function=false;
        let mut module_blocked=false;
        let mut remaining=4096usize;
        let mut offset=factory.span.end;
        let mut budget=8*1024*1024usize;
        for raw in text.get(offset..).ok_or(Error::Invalid)?.split_inclusive('\n') {
            let start=offset;
            offset+=raw.len();
            let line=raw.trim();
            if line.is_empty() || line.starts_with('#') {continue;}
            let span=start+raw.len()-raw.trim_start().len()..start+raw.trim_end().len();
            let source=Source{span,..factory.clone()};
            if slice.queries.len()+slice.unresolved.len()>1024 || line.len()>16384 {
                return Err(Error::Limit);
            }
            if raw.starts_with("def ") {
                in_function=true;
                match function(line,&source,receiver) {
                    Ok(frame) if !module_blocked=>scope=frame,
                    _=>{
                        scope=Scope{blocked:true,..Scope::default()};
                        slice.unresolved.push(source);
                    }
                }
                continue;
            }
            if !raw.starts_with(char::is_whitespace) && in_function {
                scope=Scope{blocked:module_blocked,..Scope::default()};
                in_function=false;
            }
            if (in_function && (!raw.starts_with("    ") || raw.starts_with("     ")))
                || (!in_function && raw.starts_with(char::is_whitespace)) {
                scope.blocked=true;
            }
            if line.contains(".execute(") {
                let branches=scope.execution(line,receiver,&source,tables,&entities,&mut remaining);
                if let Ok(items)=&branches {
                    for item in items {
                        budget=budget.checked_sub(item.sql.len()+
                            (factory.path.len()+128)*(item.parameters.len()+item.definitions.len()+1))
                            .ok_or(Error::Limit)?;
                    }
                }
                slice.queries.push(Query{caller:scope.caller.clone(),execution:source.clone(),branches});
                // A result assignment shadows a previous binding even if
                // SQLite returns no rows. Never reuse its earlier value.
                if let Some((head,_))=line.split_once(".execute(") {
                    if let Some((lhs,_))=head.split_once('=') {
                        let key=lhs.trim();
                        scope.values.remove(key);
                        scope.parameters.remove(key);
                        scope.cursors.remove(key);
                        if key==receiver {scope.blocked=true;}
                    }
                }
            } else if !scope.blocked && scope.assign(line,receiver,source.clone()).is_err() {
                scope.blocked=true;
            }
            if scope.blocked {
                if !in_function {module_blocked=true;}
                slice.unresolved.push(source);
            }
        }
        Ok(slice)
    }
}
