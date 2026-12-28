//! Build symbolic language fields directly from the authorized action receipts.
//! A missing selected output invalidates the detached batch, never an old head.
pub mod installed;
use super::{
    arkts, cangjie, llvm_flow, Collected, File, Invocation, Language, Scope,
    fields::{Error, Fields, Source}, intake::{Batch, Tool},
};
use crate::{contract::Report, publish::Key, workspace::capture::Capture};
use std::collections::BTreeMap;
use triai_core::package::Nat;

pub enum Reports<'a> {
    Cangjie(cangjie::Reports<'a>, Vec<llvm_flow::Input<'a>>),
    ArkTs(arkts::Reports<'a>),
}

/// The receipt store and identity policies are held by the installing host.
/// Source paths alone are never sufficient to locate an output.
pub trait Policy: Send + Sync {
    fn reports(&self, scope: &Scope, file: &File) -> Option<Reports<'_>>;
    fn lexical(&self, scope: &Scope, file: &File, invocation: &Invocation,
        report: &Report, dictionary: &BTreeMap<Nat, Key>) -> bool;
    fn cangjie(&self) -> &dyn cangjie::Policy;
    fn arkts(&self) -> &dyn arkts::Policy;
    fn flow(&self) -> &dyn llvm_flow::Authority;
    /// Resolve cross-file projections after the whole target has been collected.
    /// Return an empty set only if the authorized import inventory is empty.
    fn imports(&self, batch: &Batch, workspace: &Capture, unit: &Collected,
        file: &File) -> Result<Vec<Fields>, Error>;
}

impl Batch {
    pub fn project(&self, workspace: &Capture, tools: &[Tool], policy: &dyn Policy,
        live: &dyn Fn() -> bool) -> Result<Vec<Fields>, Error> {
        if !self.gaps.is_empty() || self.collected.is_empty() { return Err(Error::Incomplete); }
        let mut fields = Vec::new();
        for unit in self.collected.values().flat_map(|group| group.values()) {
            let scope = unit.scope();
            if !live() || self.input != scope.upstream { return Err(Error::Scope); }
            let mut matching = tools.iter().filter(|tool|
                tool.digest == scope.group.tool && tool.language == scope.language
                && tool.environment == unit.environment);
            let tool = matching.next().ok_or(Error::Incomplete)?;
            if matching.next().is_some() { return Err(Error::Identity); }
            for file in scope.revisions.keys() {
                if !live() { return Err(Error::Scope); }
                let source = || Source { workspace, manifest: &tool.manifest, file };
                fields.push(unit.automatic_lexical_fields(source(), tool.grammar.clone(),
                    |s, f, i, r, d| live() && policy.lexical(s, f, i, r, d))?);
                let reports = policy.reports(scope, file).ok_or(Error::Incomplete)?;
                match (scope.language, reports) {
                    (Language::Cangjie, Reports::Cangjie(raw, functions)) => {
                        let projected = unit.cangjie_collect(source(), raw, policy.cangjie())?;
                        fields.extend(projected.fields);
                        for input in functions {
                            if !live() { return Err(Error::Scope); }
                            fields.push(unit.cangjie_flow_fields(source(), input, policy.flow())?);
                        }
                    }
                    (Language::ArkTs, Reports::ArkTs(raw)) => {
                        fields.extend(unit.arkts_collect(source(), raw, policy.arkts())?);
                    }
                    _ => return Err(Error::Scope),
                }
                if !live() { return Err(Error::Scope); }
                fields.extend(policy.imports(self, workspace, unit, file)?);
            }
        }
        if !live() || !self.covers_sources(workspace, &fields) { return Err(Error::Scope); }
        Ok(fields)
    }
}
