//! Comparison rows are produced by a single authorized two-manifest reader.
//! The left and right release identities never default to Head.
pub mod query;
#[cfg(feature = "native")]
pub mod native;
use crate::protocol::{
    Error, Permission, Scope,
    local::{LocalInput, LocalOutput},
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use triai_core::{
    package::Nat,
    session::{Grant, Lease, Revision, SessionError, Sessions},
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    Candidate(Nat, Nat),          // R50, never implicitly accepted
    Judgement(Nat, Nat, bool),    // R49
    LostBinding(Nat),             // R53
    RemovedUse(Nat),              // R70
    Compatibility(Nat, Nat, Nat), // R71
    Advice(Nat, Nat),             // R83
    Conflict(Nat),                // R84
    Unresolved(Nat),              // R85
}
impl Difference {
    fn encode(&self) -> String {
        use Difference::*;
        let (rule, args) = match self {
            Candidate(a, b) => ("R50", vec![a.to_string(), b.to_string()]),
            Judgement(a, b, sign) => (
                "R49",
                vec![a.to_string(), b.to_string(), u8::from(*sign).to_string()],
            ),
            LostBinding(u) => ("R53", vec![u.to_string()]),
            RemovedUse(u) => ("R70", vec![u.to_string()]),
            Compatibility(a, b, u) => ("R71", vec![a.to_string(), b.to_string(), u.to_string()]),
            Advice(u, b) => ("R83", vec![u.to_string(), b.to_string()]),
            Conflict(u) => ("R84", vec![u.to_string()]),
            Unresolved(u) => ("R85", vec![u.to_string()]),
        };
        json!({"relation":rule,"arguments_after_change":args}).to_string()
    }
}
fn map_error(e: SessionError) -> Error {
    match e {
        SessionError::NoRelease => Error::NoRelease,
        SessionError::AccessDenied => Error::Forbidden,
        _ => Error::BadCursor,
    }
}
enum Held {
    Memory([Lease; 2]),
    #[cfg(feature = "native")]
    Native([triai_store::catalog::ReadLease; 2]),
}
impl Held {
    fn pair(&self) -> [&Lease; 2] {
        match self {
            Self::Memory(pair) => pair.each_ref(),
            #[cfg(feature = "native")]
            Self::Native(pair) => pair.each_ref().map(|pin| pin.session_lease()),
        }
    }
}
pub struct Comparison {
    workspace: String,
    leases: Held,
    rows: Vec<Difference>,
    cursor: Option<String>,
    offset: usize,
    done: bool,
}
impl Comparison {
    pub fn pin(
        sessions: &Sessions,
        grants: [&Grant; 2],
        scope: &Scope<'_>,
        request: &LocalInput,
        expires: Instant,
        load: impl FnOnce(&Revision, &Revision) -> Result<Vec<Difference>, Error>,
    ) -> Result<Self, Error> {
        let LocalInput::Compare {
            workspace,
            release,
            other_release,
            cursor,
        } = request
        else {
            return Err(Error::BadQuery);
        };
        if workspace != scope.workspace || !scope.permissions.contains(&Permission::Read) {
            return Err(Error::Forbidden);
        }
        if cursor.is_some() {
            return Err(Error::BadCursor);
        }
        let leases = [
            sessions
                .open(grants[0], Some(release), expires)
                .map_err(map_error)?,
            sessions
                .open(grants[1], Some(other_release), expires)
                .map_err(map_error)?,
        ];
        let now = Instant::now();
        let left = leases[0].read(grants[0], now).map_err(map_error)?;
        let right = leases[1].read(grants[1], now).map_err(map_error)?;
        if left.rules != right.rules {
            return Err(Error::BadProtocol);
        }
        let rows = load(left, right)?;
        Ok(Self::from_rows(workspace, Held::Memory(leases), rows))
    }

    fn from_rows(workspace: &str, leases: Held, rows: Vec<Difference>) -> Self {
        let mut seen = BTreeSet::new();
        // Deduplicate identical facts, never group by the left declaration alone.
        let rows = rows
            .into_iter()
            .filter(|r| seen.insert(r.clone()))
            .collect();
        Self {
            workspace: workspace.to_owned(),
            leases,
            rows,
            cursor: None,
            offset: 0,
            done: false,
        }
    }

    pub fn page(
        &mut self,
        grants: [&Grant; 2],
        scope: &Scope<'_>,
        request: LocalInput,
        limit: usize,
    ) -> Result<LocalOutput, Error> {
        let LocalInput::Compare {
            workspace,
            release,
            other_release,
            cursor,
        } = request
        else {
            return Err(Error::BadQuery);
        };
        if workspace != self.workspace
            || workspace != scope.workspace
            || !scope.permissions.contains(&Permission::Read)
        {
            return Err(Error::Forbidden);
        }
        if !(1..=100).contains(&limit) {
            return Err(Error::BadQuery);
        }
        if self.done || cursor != self.cursor {
            return Err(Error::BadCursor);
        }
        let end = (self.offset + limit).min(self.rows.len());
        let differences = self.rows[self.offset..end]
            .iter()
            .map(Difference::encode)
            .collect();
        let now = Instant::now();
        for ((lease, grant), expected) in self
            .leases
            .pair()
            .into_iter()
            .zip(grants)
            .zip([&release, &other_release])
        {
            if lease.read(grant, now).map_err(map_error)?.id != *expected {
                return Err(Error::BadCursor);
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.cursor = if end == self.rows.len() {
            None
        } else {
            let id = NEXT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| Error::Busy)?;
            Some(format!("compare-{id}"))
        };
        self.offset = end;
        self.done = self.cursor.is_none();
        Ok(LocalOutput::Compare {
            release,
            other_release,
            differences,
            next_cursor: self.cursor.clone(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use triai_core::session::Target;
    #[test]
    fn ties_survive_paging_and_both_grants_are_live() {
        let mut sessions = Sessions::default();
        let mut parent = None;
        for (n, id) in ["left", "right", "later"].into_iter().enumerate() {
            let target = Target {
                generation: n as u64 + 1,
                fingerprint: id.into(),
            };
            sessions.observe(target.clone()).unwrap();
            sessions
                .publish(
                    parent,
                    Revision {
                        id: id.into(),
                        target,
                        rules: "triai/1".into(),
                    },
                )
                .unwrap();
            parent = Some(id);
        }
        let l = sessions.connect("left".into());
        let r = sessions.connect("right".into());
        let grants = [&l, &r];
        let scope = Scope {
            workspace: "w",
            permissions: &BTreeSet::from([Permission::Read]),
        };
        let request = |cursor| LocalInput::Compare {
            workspace: "w".into(),
            release: "left".into(),
            other_release: "right".into(),
            cursor,
        };
        let mut compare = Comparison::pin(
            &sessions,
            grants,
            &scope,
            &request(None),
            Instant::now() + Duration::from_secs(10),
            |a, b| {
                assert_eq!((a.id.as_str(), b.id.as_str()), ("left", "right"));
                Ok(vec![
                    Difference::Candidate(1.into(), 2.into()),
                    Difference::Candidate(1.into(), 3.into()),
                    Difference::Conflict(4.into()),
                ])
            },
        )
        .unwrap();
        assert!(!sessions.retire("left"));
        let mut cursor = None;
        for dest in ["2", "3"] {
            let LocalOutput::Compare {
                differences,
                next_cursor,
                ..
            } = compare.page(grants, &scope, request(cursor), 1).unwrap()
            else {
                panic!()
            };
            let row: serde_json::Value = serde_json::from_str(&differences[0]).unwrap();
            assert_eq!(row["arguments_after_change"][1], dest);
            cursor = next_cursor;
        }
        sessions.revoke(&r);
        assert!(matches!(
            compare.page(grants, &scope, request(cursor), 1),
            Err(Error::Forbidden)
        ));
    }
}
