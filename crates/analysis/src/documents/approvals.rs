//! Approval rows are inputs to an atomic staging step. A model response alone
//! never authorizes a review or a certificate.
use super::ReviewInput;
use serde::Deserialize;
use std::collections::BTreeSet;
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Proposer,
    Reviewer,
    Issuer,
}

/// Implementations check the authenticated principal and grant on the exact
/// bytes, workspace, release and object. Never trust a role in the payload.
pub trait Authority {
    fn authorized(
        &self,
        base: &Package,
        role: Role,
        principal: &str,
        id: &ObjectId,
        bytes: &[u8],
    ) -> bool;
}

pub(super) fn archived<'a>(base: &'a Package, id: &ObjectId) -> Result<&'a [u8], Error> {
    let mut objects = base.objects.iter().filter(|(key, _)| key == id);
    let bytes = &objects.next().ok_or(Error::BadSource)?.1;
    if bytes.is_empty() || objects.any(|(_, other)| other != bytes) {
        return Err(Error::BadSource);
    }
    Ok(bytes)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Publish,
    Reject,
    Withdraw,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    reviewer: String,
    proposer: String,
    task: Nat,
    input: ObjectId,
    response: ObjectId,
    snapshot: Nat,
    item: Nat,
    claim: Nat,
    fragment: Nat,
    action: Action,
    previous: Option<Nat>,
}

fn sourced(p: &Package, table: &str, args: &[Nat], object: &ObjectId) -> bool {
    let row = (table.to_owned(), args.to_vec());
    p.rows.contains(&row)
        && p.sources
            .iter()
            .any(|(r, id, _, _, _)| r == &row && id == object)
}

/// `parent` is the already verified published package, never a proposed one.
/// Caller inserts all returned sources together only after successful checking.
pub fn project(
    base: &Package,
    parent: Option<&Package>,
    reviews: &[ReviewInput],
    host: &dyn Authority,
) -> Result<Vec<Source>, Error> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for review in reviews {
        review.validate(base)?;
        let (task, input, response, decision) = &review.approval;
        let bytes = archived(base, decision)?;
        let d: Decision = serde_json::from_slice(bytes).map_err(|_| Error::BadSource)?;
        if d.task != *task
            || d.input != *input
            || d.response != *response
            || d.snapshot != review.snapshot
            || d.fragment != review.fragment
            || d.item != review.item
            || d.claim != review.claim
            || d.proposer.trim().is_empty()
            || d.reviewer.trim().is_empty()
            || d.proposer == d.reviewer
            || !host.authorized(
                base,
                Role::Proposer,
                &d.proposer,
                input,
                archived(base, input)?,
            )
            || !host.authorized(
                base,
                Role::Proposer,
                &d.proposer,
                response,
                archived(base, response)?,
            )
            || !host.authorized(base, Role::Reviewer, &d.reviewer, decision, bytes)
            || !sourced(
                base,
                "taskInput",
                &[task.clone(), d.fragment.clone()],
                input,
            )
            || !sourced(
                base,
                "candidateItem",
                &[task.clone(), d.item.clone(), d.claim.clone()],
                response,
            )
        {
            return Err(Error::BadSource);
        }
        let args = vec![d.snapshot.clone(), d.item.clone()];
        if !seen.insert(args.clone())
            || base.rows.iter().any(|(table, row)| {
                matches!(table.as_str(), "published" | "rejected") && row == &args
            })
        {
            return Err(Error::BadPackage);
        }
        let name = match (d.action, d.previous) {
            (Action::Publish, None) => "published",
            (Action::Reject, None) => "rejected",
            (Action::Withdraw, Some(old)) => {
                let prior = parent.ok_or(Error::BadSource)?;
                if base.parent.as_ref() != Some(&prior.release)
                    || old == d.snapshot
                    || !prior
                        .rows
                        .contains(&("published".into(), vec![old.clone(), d.item.clone()]))
                    || !prior.rows.contains(&(
                        "candidateAt".into(),
                        vec![old, d.fragment.clone(), d.claim.clone(), d.item.clone()],
                    ))
                    || !sourced(prior, "taskInput", &[task.clone(), d.fragment], input)
                    || !sourced(
                        prior,
                        "candidateItem",
                        &[task.clone(), d.item, d.claim],
                        response,
                    )
                {
                    return Err(Error::BadSource);
                }
                "rejected"
            }
            _ => return Err(Error::BadSource),
        };
        result.push((
            (name.into(), args),
            decision.clone(),
            0.into(),
            Nat::from(bytes.len() as u64),
            "review/1".into(),
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Host;
    impl Authority for Host {
        fn authorized(&self, _: &Package, role: Role, user: &str, _: &ObjectId, _: &[u8]) -> bool {
            matches!(
                (role, user),
                (Role::Proposer, "agent") | (Role::Reviewer, "alice") | (Role::Issuer, "issuer")
            )
        }
    }
    fn key(s: &str) -> ObjectId {
        ObjectId::Name(s.to_owned())
    }
    fn fixture(action: &str, reviewer: &str, previous: Option<u64>) -> (Package, ReviewInput) {
        let mut p=Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"dictionary":[],"objects":[],"sources":[],"approvals":[]}"#).unwrap();
        let snap = u64::from(previous.is_some());
        let decision=serde_json::to_vec(&serde_json::json!({"reviewer":reviewer,"proposer":"agent","task":1,
            "snapshot":snap,"fragment":2,"claim":3,"item":4,"action":action,"previous":previous,"input":"i","response":"r"})).unwrap();
        let a = ReviewInput {
            snapshot: snap.into(),
            fragment: 2.into(),
            claim: 3.into(),
            item: 4.into(),
            approval: (1.into(), key("i"), key("r"), key(action)),
        };
        p.approvals.push(a.approval.clone());
        p.objects = vec![
            (key("i"), vec![1]),
            (key("r"), vec![2]),
            (key(action), decision),
        ];
        p.rows = vec![
            (
                "candidateAt".into(),
                vec![snap.into(), 2.into(), 3.into(), 4.into()],
            ),
            ("candidateItem".into(), vec![1.into(), 4.into(), 3.into()]),
            ("taskInput".into(), vec![1.into(), 2.into()]),
        ];
        for (n, id) in [(1, "r"), (2, "i")] {
            p.sources.push((
                p.rows[n].clone(),
                key(id),
                0.into(),
                1.into(),
                "proposal/1".into(),
            ));
        }
        (p, a)
    }
    #[test]
    fn withdrawals_need_prior_publication_and_independent_human() {
        let (mut old, accept) = fixture("publish", "alice", None);
        let accepted = project(&old, None, &[accept], &Host).unwrap();
        let (mut new, revoke) = fixture("withdraw", "alice", Some(0));
        new.parent = Some(old.release.clone());
        new.release = "r2".into();
        let batch = [revoke];
        assert_eq!(
            project(&new, Some(&old), &batch, &Host),
            Err(Error::BadSource)
        );
        old.rows.push(accepted[0].0.clone());
        let before = old.clone();
        let rows = project(&new, Some(&old), &batch, &Host).unwrap();
        assert_eq!(rows[0].0.0, "rejected");
        assert_eq!(old, before);
        assert_eq!(old.rows.last().unwrap().0, "published");
        for user in ["agent", "issuer"] {
            let (bad, r) = fixture("reject", user, None);
            assert_eq!(project(&bad, None, &[r], &Host), Err(Error::BadSource));
        }
    }
    #[test]
    fn repeated_decision_and_wrong_response_are_atomic_failures() {
        let (mut p, r) = fixture("reject", "alice", None);
        assert_eq!(
            project(&p, None, std::slice::from_ref(&r), &Host).unwrap()[0]
                .0
                .0,
            "rejected"
        );
        let both = [r.clone(), r];
        assert_eq!(project(&p, None, &both, &Host), Err(Error::BadPackage));
        p.sources[0].1 = key("i");
        assert_eq!(project(&p, None, &both, &Host), Err(Error::BadSource));
        p.sources[0].1 = key("r");
        p.rows
            .insert(2, ("published".into(), vec![0.into(), 4.into()]));
        assert_eq!(project(&p, None, &both, &Host), Err(Error::BadPackage));
    }
}
