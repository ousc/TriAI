//! Event fields follow calls::{Method, Call}. Each record spans the whole
//! declaration or call. All nested spans are absolute UTF-8 byte ranges in
//! the same observed file. Nullable fields require explicit null: silently
//! dropping written_position would turn a supplied argument into a default.
use crate::{
    calls::{Argument, Call, Located, Method},
    compiler::Archive,
    contract::{Language, Report},
    projection::{Error, begin, read},
};
use serde::{Deserialize, Deserializer};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::Nat;

#[cfg(test)]
pub(super) mod tests;

fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: Nat,
    span: Range<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Actual {
    value: Node,
    #[serde(deserialize_with = "nullable")]
    ty: Option<Nat>,
    #[serde(deserialize_with = "nullable")]
    written_position: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Event {
    Method {
        declaration: Node,
        #[serde(deserialize_with = "nullable")]
        slot: Option<Nat>,
        static_dispatch: bool,
        concrete: bool,
        parameters: Vec<(Node, Nat)>,
    },
    Call {
        owner: Nat,
        site: Node,
        reference: Node,
        #[serde(deserialize_with = "nullable")]
        receiver: Option<Node>,
        written_count: usize,
        #[serde(deserialize_with = "nullable")]
        expanded: Option<Vec<Actual>>,
    },
}

#[derive(Default)]
struct Anchors {
    positions: BTreeMap<Nat, Range<usize>>,
    declarations: BTreeSet<Nat>,
    sites: BTreeSet<Nat>,
    references: BTreeSet<Nat>,
    formals: BTreeSet<Nat>,
}

impl Anchors {
    fn locate(&mut self, node: Node, outer: &Range<usize>, source: &str) -> Result<Located, Error> {
        if node.span.is_empty() || node.span.start < outer.start || node.span.end > outer.end
            || source.get(node.span.clone()).is_none()
        {
            return Err(Error::InvalidSpan);
        }
        // A nested call can also be an argument of an outer call.
        if self.positions.insert(node.id.clone(), node.span.clone()).is_some_and(|s| s != node.span) {
            return Err(Error::Inconsistent);
        }
        Ok(Located { id: node.id, span: node.span })
    }

    fn project(&mut self, record: Event, outer: Range<usize>, source: &str) -> Result<Report, Error> {
        match record {
            Event::Method { declaration, slot, static_dispatch, concrete, parameters } => {
                let declaration = self.locate(declaration, &outer, source)?;
                if !self.declarations.insert(declaration.id.clone()) {
                    return Err(Error::Inconsistent);
                }
                let mut previous_end = outer.start;
                let mut params = Vec::with_capacity(parameters.len());
                for (node, ty) in parameters {
                    let value = self.locate(node, &outer, source)?;
                    if value.span.start < previous_end || !self.formals.insert(value.id.clone()) {
                        return Err(Error::Inconsistent);
                    }
                    previous_end = value.span.end;
                    params.push((value, ty));
                }
                Ok(Method { declaration, slot, static_dispatch, concrete, parameters: params }.project())
            }
            Event::Call { owner, site, reference, receiver, written_count, expanded } => {
                let site = self.locate(site, &outer, source)?;
                if written_count > site.span.len()
                    || !self.sites.insert(site.id.clone()) || owner == site.id || owner == reference.id
                    || !self.references.insert(reference.id.clone())
                {
                    return Err(Error::Inconsistent);
                }
                let reference = self.locate(reference, &site.span, source)?;
                let mut seen = BTreeSet::from([owner.clone(), site.id.clone(), reference.id.clone()]);
                let receiver = receiver.map(|r| self.locate(r, &site.span, source)).transpose()?;
                if receiver.as_ref().is_some_and(|r| !seen.insert(r.id.clone())) {
                    return Err(Error::Inconsistent);
                }
                let expanded = if let Some(actuals) = expanded {
                    let mut written = BTreeMap::new();
                    let mut args = Vec::with_capacity(actuals.len());
                    for Actual { value, ty, written_position } in actuals {
                        let value = self.locate(value, &site.span, source)?;
                        if !seen.insert(value.id.clone()) {
                            return Err(Error::Inconsistent);
                        }
                        if let Some(i) = written_position {
                            if i >= written_count || written.insert(i, value.span.clone()).is_some() {
                                return Err(Error::Inconsistent);
                            }
                        }
                        args.push(Argument { value, ty, written_position });
                    }
                    // Expanded entries use formal order. Only the explicitly
                    // written subset has an order in the calling source.
                    let mut end = site.span.start;
                    if written.len() != written_count {
                        return Err(Error::Inconsistent);
                    }
                    for span in written.values() {
                        if span.start < end {
                            return Err(Error::Inconsistent);
                        }
                        end = span.end;
                    }
                    Some(args)
                } else {
                    None
                };
                Ok(Call { owner, site, reference, receiver, written_count, expanded }.project())
            }
        }
    }
}

pub(super) fn project(
    language: Language, archive: &Archive, source: &str, sidecar: &[u8],
) -> Result<Report, Error> {
    let mut out = begin(archive);
    let mut anchors = Anchors::default();
    for record in read::<Event>(language, archive, source, sidecar)? {
        let projected = anchors.project(record.event, record.span, source)?;
        out.facts.extend(projected.facts);
        out.diagnostics.extend(projected.diagnostics);
    }
    let roles = [anchors.declarations, anchors.formals, anchors.sites, anchors.references];
    for (i, ids) in roles.iter().enumerate() {
        if roles[..i].iter().any(|other| !ids.is_disjoint(other)) {
            return Err(Error::Inconsistent);
        }
    }
    Ok(out)
}
