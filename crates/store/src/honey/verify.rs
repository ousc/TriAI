//! Compare untrusted wire bytes with a snapshot pinned by the service from
//! the caller's intended release. Never select a snapshot from the wire header.
use crate::catalog::{self, snapshot::Snapshot};
use triai_core::{
    honey::{self, Honey},
    package::Nat,
    session::Grant,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    Release,
    Rules,
    Rule,
    Arguments,
    Domain,
    Tables,
    Rows,
    Sources,
    Dictionary,
    Objects,
    Approvals,
    Member,
    Quotes,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Access(#[from] catalog::Error),
    #[error("invalid evidence envelope: {0:?}")]
    Envelope(honey::Error),
    #[error("first discrepancy: {0:?}")]
    Mismatch(Mismatch),
    #[error("reference evaluation incomplete: {0:?}")]
    Evaluation(honey::Error),
}

/// A single reference evaluation produces the entire expected projection,
/// including the answer and quote witnesses. A budget error is never false.
pub fn verify(
    snapshot: &Snapshot,
    grant: &Grant,
    rule: &str,
    args: &[Nat],
    wire: &[u8],
    budget: usize,
) -> Result<bool, Error> {
    let revision = snapshot.lease().revision(grant)?;
    let supplied = Honey::decode(wire).map_err(|err| match err {
        honey::Error::WrongRules => Error::Mismatch(Mismatch::Rules),
        other => Error::Envelope(other),
    })?;
    let actual = supplied.projection();
    let compare = |equal, reason| if equal { Ok(()) } else { Err(Error::Mismatch(reason)) };
    compare(actual.release == revision.id, Mismatch::Release)?;
    compare(actual.rules_sha256 == revision.rules, Mismatch::Rules)?;
    compare(actual.rule == rule, Mismatch::Rule)?;
    compare(actual.args == args, Mismatch::Arguments)?;
    let package = snapshot.package(grant)?;
    let reference = honey::explain(package, rule, args, budget).map_err(Error::Evaluation)?;
    snapshot.lease().revision(grant)?;
    let expected = reference.projection();
    compare(actual.ids == expected.ids, Mismatch::Domain)?;
    compare(actual.tables == expected.tables, Mismatch::Tables)?;
    compare(actual.rows == expected.rows, Mismatch::Rows)?;
    compare(actual.sources == expected.sources, Mismatch::Sources)?;
    compare(actual.dictionary == expected.dictionary, Mismatch::Dictionary)?;
    compare(actual.objects == expected.objects, Mismatch::Objects)?;
    compare(actual.approvals == expected.approvals, Mismatch::Approvals)?;
    compare(actual.member == expected.member, Mismatch::Member)?;
    compare(actual.quotes == expected.quotes, Mismatch::Quotes)?;
    snapshot.lease().revision(grant)?;
    Ok(expected.member)
}
