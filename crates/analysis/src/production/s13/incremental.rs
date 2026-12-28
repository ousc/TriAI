//! Frozen, read-only S13 index. Source provenance is part of state equality:
//! a matching SQL spelling is insufficient to transplant old declarations.
use super::{
    Error, Frozen, History, Id, Input, Report, Result, Source, State,
    entities::{self, Entity, Selection}, queries::{self, Slice},
};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

/// Query and guarded rendering ordinals within this index only.
pub type Use = (usize,usize);

#[derive(Clone)]
struct Checkpoint {
    file: Source,
    steps: Range<usize>,
    before: State,
    generations: Range<u64>,
    cost: usize,
}

#[derive(Default)]
pub(super) struct Chain<'a> {
    prior: Option<&'a Index<'a>>,
    files: BTreeMap<u64,Checkpoint>,
    track: bool,
    reused: BTreeSet<u64>,
}

impl Chain<'_> {
    pub(super) fn record(&mut self,version:u64,file:Source,steps:Range<usize>,
        before:State,generations:Range<u64>,cost:usize)
    {
        if self.track {
            self.files.insert(version,Checkpoint{file,steps,before,generations,cost});
        }
    }

    pub(super) fn restore(&mut self,version:u64,file:&Source,current:&mut History<'_>,
        serial:&mut u64,budget:&mut usize) -> Result<bool>
    {
        let Some(old)=self.prior else {return Ok(false)};
        let plan=&old.history;
        if plan.failure_record.is_some() || current.failure_record.is_some()
            || plan.connection.deployment!=current.connection.deployment
            || plan.connection.catalog!=current.connection.catalog
            || plan.connection.dialect!=current.connection.dialect
            || plan.connection.namespace!=current.connection.namespace || plan.mode!=current.mode
        { return Ok(false); }
        let Some(saved)=old.files.get(&version) else {return Ok(false)};
        // The high-water mark matters even if every new object was dropped
        // or rolled back. An active transaction has two distinct catalogs.
        if &saved.file!=file || saved.generations.start!=*serial || current.state!=saved.before {
            return Ok(false);
        }
        let steps=plan.steps.get(saved.steps.clone()).ok_or(Error::Invalid)?;
        *budget=budget.checked_sub(saved.cost).ok_or(Error::Limit)?;
        let start=current.steps.len();
        current.steps.extend_from_slice(steps);
        if let Some(last)=steps.last() {current.state=last.after.clone();}
        *serial=saved.generations.end;
        self.files.insert(version,Checkpoint{steps:start..current.steps.len(),..saved.clone()});
        self.reused.insert(version);
        Ok(true)
    }
}

#[derive(Default)]
pub struct Changes {
    /// Includes files inserted, replaced, deleted or no longer reachable.
    pub changed_files: BTreeSet<u64>,
    pub restored: BTreeSet<u64>,
    pub replayed: BTreeSet<u64>,
    pub invalidated_tables: BTreeSet<String>,
    pub rebound: BTreeSet<Use>,
    pub retained: BTreeSet<Use>,
    pub rebuilt_module: bool,
}

#[derive(Default)]
pub struct Dependencies {
    /// SQL digest groups identical query text without merging guarded uses.
    pub sql:BTreeMap<Id,BTreeSet<Use>>,
    pub scopes:BTreeMap<String,BTreeSet<Use>>,
    pub tables:BTreeMap<u64,BTreeSet<Use>>,
    pub columns:BTreeMap<u64,BTreeSet<Use>>,
    pub converters:BTreeMap<(Id,usize),BTreeSet<Use>>,
    pub unresolved:BTreeSet<Use>,
}

impl Dependencies {
    fn collect(slice:&Slice,models:&[Entity]) -> Result<Self> {
        let mut index=Self::default();
        let mut budget=65536usize;
        for (q,query) in slice.queries.iter().enumerate() {
            let Ok(branches)=&query.branches else {continue};
            for (b,branch) in branches.iter().enumerate() {
                let key=(q,b);
                index.sql.entry(Sha256::digest(branch.sql.as_bytes()).into()).or_default().insert(key);
                for name in &branch.relations {
                    budget=budget.checked_sub(1).ok_or(Error::Limit)?;
                    index.scopes.entry(name.clone()).or_default().insert(key);
                }
                let Ok(list)=&branch.accesses else {index.unresolved.insert(key);continue};
                for access in list {
                    index.tables.entry(access.table_generation).or_default().insert(key);
                    index.columns.entry(access.column_generation).or_default().insert(key);
                    for link in &access.fields {
                        budget=budget.checked_sub(1).ok_or(Error::Limit)?;
                        let model=models.iter().filter(|e|e.table==access.table && e.class==link.entity)
                            .filter_map(|e|e.fields.get(&link.name)).find(|field|field.declaration==link.source)
                            .ok_or(Error::Invalid)?;
                        if let Some(converter)=&model.converter {
                            let s=&converter.source;
                            index.converters.entry((s.object,s.span.start)).or_default().insert(key);
                        }
                    }
                }
            }
        }
        Ok(index)
    }
}

pub struct Index<'a> {
    history: History<'a>,
    files: BTreeMap<u64,Checkpoint>,
    model_keys: BTreeMap<String,Vec<(String,Source)>>,
    slice: Slice,
    uses: Dependencies,
    changes: Changes,
}

impl<'a> Index<'a> {
    pub fn history(&self) -> &History<'a> { &self.history }
    pub fn queries(&self) -> &Slice { &self.slice }
    pub fn dependencies(&self) -> &Dependencies { &self.uses }
    pub fn changes(&self) -> &Changes { &self.changes }
    pub fn migration(&self,version:u64) -> Option<(&Source,Range<usize>)> {
        self.files.get(&version).map(|f|(&f.file,f.steps.clone()))
    }

    /// Only a host-created immutable index may seed a later revision.
    /// A failed refresh leaves the previous index and its frozen tree intact.
    pub fn build(prior:Option<&Index<'_>>, frozen:&'a Frozen, input:&Input<'_>,
        selections:&[Selection<'_>], failed:Option<&Report>, authorize:impl FnOnce(&Report)->bool)
        -> Result<Self>
    {
        if selections.len()>16 {return Err(Error::Limit);}
        let mut chain=Chain{prior,track:true,..Chain::default()};
        let history=super::advance(frozen,input,failed,authorize,&mut chain)?;
        let models=selections.iter().map(|s|entities::expected(frozen,&history.connection,s))
            .collect::<Result<Vec<_>>>()?;
        let mut model_keys=BTreeMap::<String,Vec<(String,Source)>>::new();
        for model in &models {
            // Whole module digest covers inherited fields and converter bodies.
            model_keys.entry(model.table.clone()).or_default()
                .push((model.class.clone(),model.class_definition.clone()));
        }
        let mut changes=Changes{restored:chain.reused,..Changes::default()};
        for (&version,file) in &chain.files {
            if !changes.restored.contains(&version) {changes.replayed.insert(version);}
            if prior.and_then(|i|i.files.get(&version)).is_none_or(|prev|prev.file!=file.file) {
                changes.changed_files.insert(version);
            }
        }
        if let Some(last)=history.steps.last().filter(|_|history.failure.is_some()) {
            changes.replayed.insert(last.version);
            changes.changed_files.insert(last.version);
        }
        let catalog=&history.state.committed;
        if let Some(old)=prior {
            for &version in old.files.keys() {
                if !chain.files.contains_key(&version) {changes.changed_files.insert(version);}
            }
            let previous=&old.history.state.committed;
            for name in previous.keys().chain(catalog.keys()).chain(model_keys.keys()).chain(old.model_keys.keys()) {
                if previous.get(name)!=catalog.get(name) || model_keys.get(name)!=old.model_keys.get(name) {
                    changes.invalidated_tables.insert(name.clone());
                }
            }
        }

        let reusable=prior.filter(|old| {
            let a=&old.history.connection;
            let b=&history.connection;
            a.factory==b.factory && a.deployment==b.deployment && a.catalog==b.catalog
                && a.dialect==b.dialect && a.namespace==b.namespace
                // A partial rendering may already have consumed parser budget
                // before its enclosing call failed. Re-extract the whole module.
                && old.slice.queries.iter().all(|q|q.branches.is_ok())
        });
        let slice=if let Some(old)=reusable {
            let mut dirty=old.uses.unresolved.clone();
            for name in &changes.invalidated_tables {
                // Name scope, not only previous hits: a new column can turn a
                // previously unqualified reference into an ambiguous one and
                // alter wildcard expansion or an implicit INSERT position.
                if let Some(keys)=old.uses.scopes.get(name) {dirty.extend(keys.iter().copied());}
            }
            let mut slice=old.slice.clone();
            slice.snapshot=history.connection.snapshot.clone();
            slice.prefix=history.steps.len();
            let mut remaining=4096usize;
            for (q,query) in slice.queries.iter_mut().enumerate() {
                let branches=query.branches.as_mut().map_err(|_|Error::Invalid)?;
                for (b,branch) in branches.iter_mut().enumerate() {
                    let key=(q,b);
                    if !dirty.contains(&key) {
                        let count=branch.accesses.as_ref().map_err(|_|Error::Invalid)?.len();
                        if let Some(left)=remaining.checked_sub(count) {
                            remaining=left;
                            changes.retained.insert(key);
                            continue;
                        }
                    }
                    // Consume the shared allowance in the same order as a
                    // clean extraction, including unsuccessful partial binds.
                    match queries::rebind(branch,catalog,&models,&mut remaining) {
                        Ok(bound)=>{
                            branch.relations=bound.relations;
                            branch.accesses=bound.accesses;
                        }
                        Err(error)=>{
                            branch.relations.clear();
                            branch.accesses=Err(error);
                        }
                    }
                    changes.rebound.insert(key);
                }
            }
            slice
        } else {
            changes.rebuilt_module=true;
            let slice=history.queries(history.steps.len(),selections)?;
            for (q,query) in slice.queries.iter().enumerate() {
                if let Ok(branches)=&query.branches {
                    changes.rebound.extend((0..branches.len()).map(|b|(q,b)));
                }
            }
            slice
        };
        let uses=Dependencies::collect(&slice,&models)?;
        Ok(Self{history,files:chain.files,model_keys,slice,uses,changes})
    }
}
