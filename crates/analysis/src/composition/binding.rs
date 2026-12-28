//! Build-time obligations for claims over an already produced package. No
//! tuple is synthesized from an upper bound, and no IR enters the release.
use super::{Certificate, Domain, Id, Port, Strength, Trace};
use crate::{contract::{Origin, Owner}, publish::Policy, runtime::release::Grant};
use sha2::{Digest, Sha256};
use triai_core::{
    interpreter::Evaluator, package::{Error, Nat, Package, identity_key}, plan::Plan,
};

pub enum Relation {
    /// The selected load, export, declaration and source mapping must
    /// witness the same symbol and calling convention, including return ABI.
    CandidateLink {
        instance: Nat, declaration: Nat, implementation: Nat, library: Nat,
        symbol: Nat, abi: Nat, layout: Nat, result: Nat,
    },
    CandidateConnection { sender: Nat, receiver: Nat, context: Nat },
    RecordedChain { run: Nat, send: Nat, write: Nat, object: Nat },
}

/// Independent current host pins; never recover these from a proposal.
pub struct Pins<'a> {
    pub frontend: &'a Origin,
    pub manifest: Id,
    pub domain: &'a Domain,
    pub proof: Id,
    pub runtime: &'a Grant,
}

pub struct Mapping<'a> {
    pub certificate: &'a Certificate<'a>,
    pub port: Port,
    pub trace: &'a Trace,
    pub relation: Relation,
    pub witness: &'a [u8],
}

/// Verify the original source of the proof, the current dependency
/// inventory and its precise language-level mapping to package coordinates.
/// These crosswalks cannot be inferred from equality of numeric IDs.
pub trait Authority {
    fn authenticates(&self, pins: &Pins<'_>, mapping: &Mapping<'_>, package: &Package) -> bool;
}

impl Mapping<'_> {
    pub(crate) fn validate(
        &self, pins: &Pins<'_>, policy: &Policy, package: &Package,
        authority: &dyn Authority,
    ) -> Result<(), Error> {
        let proof = self.certificate;
        let program = proof.program();
        let origin = program.origin();
        if program.publication().release != package.release || program.manifest() != pins.manifest
            || program.domain() != pins.domain || origin != pins.frontend
            || self.witness.is_empty() || Id::from(Sha256::digest(self.witness)) != pins.proof
            || !proof.candidate().get(&self.port).is_some_and(|set| set.contains(self.trace))
            || !policy.versions.get(&origin.producer)
                .is_some_and(|(version, owner)| *owner == Owner::Language && version == &origin.version)
        { return Err(Error::BadSource); }
        // Match the final inventory (including run names), not the bare
        // build fingerprint or a publication with the same release label.
        let mut inventory = package.sources.iter().filter(|s| s.0.0 == "validTarget");
        let source = inventory.next().ok_or(Error::BadSource)?;
        if inventory.next().is_some() || source.4 != identity_key(&["inventory", "1"])
            || !package.objects.iter().any(|(id, bytes)| id == &source.1
                && Id::from(Sha256::digest(bytes)) == pins.manifest)
        { return Err(Error::BadSource); }
        let producer = identity_key(&[&origin.producer, &origin.version]);
        if !package.objects.iter().any(|(id, bytes)| Id::from(Sha256::digest(bytes)) == origin.digest
            && package.sources.iter().any(|s| &s.1 == id && s.4 == producer))
        { return Err(Error::BadSource); }
        let plan = Plan::embedded().map_err(|_| Error::BadPackage)?;
        let evaluator = Evaluator::new(&plan, &package.ids, &package.rows, 8_000_000)
            .map_err(|_| Error::BadPackage)?;
        let require = |predicate: &str, values: &[&Nat]| -> Result<(), Error> {
            let args = values.iter().map(|v| (*v).clone()).collect::<Vec<Nat>>();
            if args.iter().any(|n| package.ids.binary_search(n).is_err()) { return Err(Error::BadSource); }
            let present = if predicate.starts_with('R') {
                evaluator.member(predicate, &args).map_err(|_| Error::BadPackage)?
            } else {
                package.rows.binary_search(&(predicate.to_owned(), args)).is_ok()
            };
            if !present { return Err(Error::BadSource); }
            Ok(())
        };
        match &self.relation {
            Relation::CandidateLink { instance, declaration, implementation, library,
                symbol, abi, layout, result } => {
                require("foreignSig", &[declaration, symbol, abi, layout, result])?;
                require("loaded", &[instance, declaration, library])?;
                require("exportSig", &[library, symbol, abi, layout, result])?;
                require("debugOrigin", &[library, symbol, implementation])?;
                require("R31", &[instance, declaration, implementation])?;
            }
            Relation::CandidateConnection { sender, receiver, context } =>
                require("R33", &[sender, receiver, context])?,
            Relation::RecordedChain { run, send, write, object } => {
                if proof.strength() != Strength::Exact
                    || !package.dictionary.iter().any(|(id, kind, key)| id == run
                        && kind == "~runtime-run" && program.publication().runs.iter()
                            .any(|name| &identity_key(&[name]) == key))
                { return Err(Error::BadSource); }
                require("R81", &[run, send, write, object])?;
            }
        }
        if !authority.authenticates(pins, self, package) { return Err(Error::BadSource); }
        Ok(())
    }
}
