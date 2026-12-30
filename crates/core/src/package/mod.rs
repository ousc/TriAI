//! Validation of serialized triai/1 release packages. No filesystem access.
mod checks;
mod wire;

pub use checks::{KEYED, validate_base};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
pub use wire::{Approval, Identity, Nat, ObjectId, Package, Row, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    BadPackage,
    BadSource,
    InvalidBase,
    StaleParent,
    DuplicateRelease,
}

impl Error {
    pub const fn code(self) -> &'static str {
        match self {
            Self::BadPackage => "BAD_PACKAGE",
            Self::BadSource => "BAD_SOURCE",
            Self::InvalidBase => "INVALID_BASE",
            Self::StaleParent => "STALE_PARENT",
            Self::DuplicateRelease => "DUPLICATE_RELEASE",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for Error {}

/// Byte-stable encoding of the components inside a dictionary entry.
pub fn identity_key<S: AsRef<str>>(parts: &[S]) -> String {
    let mut key = String::from("[");
    for (i, part) in parts.iter().enumerate() {
        if i != 0 {
            key.push(',');
        }
        key.push('"');
        for c in part.as_ref().chars() {
            match c {
                '"' | '\\' => {
                    key.push('\\');
                    key.push(c);
                }
                '\0'..='\u{1f}' => write!(key, "\\u{:04x}", c as u32).unwrap(),
                _ => key.push(c),
            }
        }
        key.push('"');
    }
    key.push(']');
    key
}

/// Identity allocation log for one successful publish, in assignment order.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Allocation {
    pub release: String,
    pub added: Vec<Identity>,
}

use serde::Serialize;

/// In-memory import/replay validator. Replaying accepted packages restores
/// identifiers even if an intermediate release removed their dictionary rows.
#[derive(Debug, Default)]
pub struct History {
    releases: BTreeSet<String>,
    assigned: BTreeMap<(String, String), Nat>,
    objects: BTreeMap<ObjectId, Vec<u8>>,
    allocations: Vec<Allocation>,
}

impl History {
    pub fn head(&self) -> Option<&str> {
        self.allocations.last().map(|a| a.release.as_str())
    }

    pub fn allocations(&self) -> &[Allocation] {
        &self.allocations
    }

    /// Plan new identities without changing history. Existing keys retain IDs.
    pub fn allocate(
        &self,
        keys: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Vec<Identity>, Error> {
        let mut next = Nat::from(255);
        next.0 += self.assigned.len();
        keys.into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|key| {
                let parts: Vec<String> =
                    serde_json::from_str(&key.1).map_err(|_| Error::BadPackage)?;
                if key.0.is_empty() || parts.is_empty() || identity_key(&parts) != key.1 {
                    return Err(Error::BadPackage);
                }
                let id = self.assigned.get(&key).cloned().unwrap_or_else(|| {
                    next.0 += 1u32;
                    next.clone()
                });
                Ok((id, key.0, key.1))
            })
            .collect()
    }

    /// Accept only after all validation passes. This performs structural
    /// checks only. Use accept_verified for producer-specific validation.
    pub fn accept(&mut self, bytes: &[u8]) -> Result<Package, Error> {
        self.accept_inner(bytes, None)
    }

    pub fn accept_verified(
        &mut self,
        bytes: &[u8],
        verifier: &dyn EvidenceVerifier,
    ) -> Result<Package, Error> {
        self.accept_inner(bytes, Some(verifier))
    }

    fn accept_inner(
        &mut self,
        bytes: &[u8],
        verifier: Option<&dyn EvidenceVerifier>,
    ) -> Result<Package, Error> {
        let package = self.preview(bytes, verifier)?;
        self.record(&package);
        Ok(package)
    }

    /// Revalidate a decoded package against this history without encoding
    /// its binary objects as JSON a second time. As with accept(), producer
    /// authenticity must have been established separately by the caller.
    pub fn accept_decoded(&mut self, package: &Package) -> Result<(), Error> {
        // Constructor invariants otherwise provided by wire::decode.
        let invalid = |id: &ObjectId| matches!(id, ObjectId::Name(s) if s.is_empty());
        if package.schema != "triai/1" || package.release.is_empty()
            || package.parent.as_deref() == Some("")
            || package.objects.iter().any(|(id, _)| invalid(id))
            || package.sources.iter().any(|s| invalid(&s.1))
            || package.approvals.iter().any(|(_, a, b, c)| invalid(a) || invalid(b) || invalid(c))
        {
            return Err(Error::BadPackage);
        }
        self.check_decoded(package, None)?;
        self.record(package);
        Ok(())
    }

    fn record(&mut self, package: &Package) {
        let mut added = Vec::new();
        for (id, kind, key) in &package.dictionary {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                self.assigned.entry((kind.clone(), key.clone()))
            {
                entry.insert(id.clone());
                added.push((id.clone(), kind.clone(), key.clone()));
            }
        }
        added.sort_unstable();
        for (id, bytes) in &package.objects {
            self.objects
                .entry(id.clone())
                .or_insert_with(|| bytes.clone());
        }
        self.releases.insert(package.release.clone());
        self.allocations.push(Allocation {
            release: package.release.clone(),
            added,
        });
    }

    /// Check a complete candidate against the current history without allocating
    /// identities or moving the head. Publication must recheck under the writer lock.
    pub fn preview(
        &self,
        bytes: &[u8],
        verifier: Option<&dyn EvidenceVerifier>,
    ) -> Result<Package, Error> {
        let package = wire::decode(bytes)?;
        self.check_decoded(&package, verifier)?;
        Ok(package)
    }

    fn check_decoded(
        &self,
        package: &Package,
        verifier: Option<&dyn EvidenceVerifier>,
    ) -> Result<(), Error> {
        if package.parent.as_deref() != self.head() {
            return Err(Error::StaleParent);
        }
        if self.releases.contains(&package.release) {
            return Err(Error::DuplicateRelease);
        }
        let mut expected = self.allocate(
            package
                .dictionary
                .iter()
                .map(|(_, kind, key)| (kind.clone(), key.clone())),
        )?;
        let mut actual = package.dictionary.iter().collect::<Vec<_>>();
        actual.sort_unstable();
        expected.sort_unstable();
        if !actual.into_iter().eq(expected.iter()) {
            return Err(Error::BadPackage);
        }
        checks::structure(package)?;
        if package
            .objects
            .iter()
            .any(|(k, v)| self.objects.get(k).is_some_and(|prev| prev != v))
        {
            return Err(Error::BadSource);
        }
        checks::sources(package, verifier)?;
        validate_base(&package.ids, &package.rows)?;
        Ok(())
    }
}

/// Applications must authenticate producer, coverage, quotes and human
/// decisions against their own formats. Opaque object bytes are not proof.
pub trait EvidenceVerifier {
    /// A verifier backed by a digest of the entire immutable package may
    /// attest all its source records at once. Never covers review approvals.
    /// None preserves individual verification for every source.
    fn attest_sources(&self, _package: &Package) -> Option<bool> {
        None
    }
    fn source(&self, package: &Package, source: &Source, excerpt: &[u8]) -> bool;
    fn approval(
        &self,
        package: &Package,
        entry: &Approval,
        input: &[u8],
        response: &[u8],
        decision: &[u8],
    ) -> bool;
}

impl Package {
    /// Parse a first release. Subsequent releases require History::accept.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        History::default().accept(bytes)
    }

    pub fn verify_evidence(&self, verifier: &dyn EvidenceVerifier) -> Result<(), Error> {
        checks::sources(self, Some(verifier))
    }
}
