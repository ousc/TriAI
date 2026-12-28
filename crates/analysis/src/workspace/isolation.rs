//! Admission boundary for build-time code. Repository contents are data, never
//! authority. Only the host supplies grants, tool images and an isolated runner.
//! No ambient environment, host paths, shell or unsandboxed fallback.
use super::{capture::{Capture, File}, manifest::Manifest};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

pub type DigestId = [u8; 32];

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
pub enum Kind {
    Build,
    Macro,
    Probe,
}

/// Keep the source location and branch conditions even if preparation fails.
/// A request names virtual inputs. The host obtains their bytes from the
/// captured revision or a separately acquired, content-addressed external.
#[derive(Debug)]
pub struct Request {
    pub kind: Kind,
    pub target: String,
    pub declaration: String,
    pub span: Range<usize>,
    pub conditions: BTreeSet<String>,
    pub unresolved: BTreeSet<String>,
    pub environment: BTreeMap<String, String>,
    pub files: BTreeMap<String, File>,
}

/// Independent host policy. The pinned plan binds the snapshot, inputs,
/// toolchain version, ordered arguments, producer, environment and operation.
/// No deserialization from the build description or the program's output.
pub struct Grant {
    pub plan: DigestId,
    pub image: DigestId,
    pub environment: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gap {
    Manifest,
    UnknownCondition,
    InvalidEnvironment,
    InvalidBoundary,
    MissingInput,
    ContentMismatch,
    Unauthorized,
    MissingTool,
    IsolationUnavailable,
    ExecutionFailed,
    InvalidReceipt,
    OpenReads,
    DivergentReplay,
}

pub struct Plan<'a> {
    id: DigestId,
    request: &'a Request,
    manifest: &'a Manifest,
    visible: BTreeMap<String, &'a [u8]>,
}

fn label(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
}

// Keys are logical names under a private, case-sensitive root. A backend
// unable to represent the namespace exactly must decline the invocation.
fn relative(s: &str) -> bool {
    !s.contains(['\\', ':']) && s.split('/').all(|p| label(p) && p != "." && p != "..")
}

impl Request {
    pub fn prepare<'a>(
        &'a self,
        capture: &'a Capture,
        manifest: &'a Manifest,
        external: &'a BTreeMap<String, Vec<u8>>,
    ) -> Result<Plan<'a>, Gap> {
        let snapshot = capture.snapshot();
        let base = snapshot.inputs();
        let prepared = manifest.prepare(
            base.workspace.clone(), base.root.clone(), base.dependencies.clone(),
        ).map_err(|_| Gap::Manifest)?;
        if &prepared.inputs != base {
            return Err(Gap::Manifest);
        }
        if !self.unresolved.is_empty() {
            return Err(Gap::UnknownCondition);
        }
        if !prepared.uncovered.is_empty() {
            return Err(Gap::MissingInput);
        }
        if !label(&self.target) || self.conditions.iter().any(|s| !label(s))
            || !self.files.contains_key(&self.declaration)
            || self.files.keys().any(|name| !manifest.requested.contains(name)
                || manifest.external.contains_key(name))
            || manifest.requested.iter().any(|name| !relative(name))
        {
            return Err(Gap::InvalidBoundary);
        }
        if self.environment.iter().any(|(key, value)| {
            key.is_empty() || value.contains('\0') || key.bytes().enumerate().any(|(i, b)| {
                !(b == b'_' || b.is_ascii_uppercase() || (i > 0 && b.is_ascii_digit()))
            })
        }) {
            return Err(Gap::InvalidEnvironment);
        }
        let mut visible = BTreeMap::new();
        let mut bindings = Vec::new();
        for name in &manifest.requested {
            // A file must never double as a directory for another input.
            if name.match_indices('/').any(|(i, _)| manifest.requested.contains(&name[..i])) {
                return Err(Gap::InvalidBoundary);
            }
            let source = self.files.get(name);
            let bytes = if let Some(file) = source {
                capture.source(file.slot.as_deref(), &file.path).ok_or(Gap::MissingInput)?
            } else {
                let expected = manifest.external.get(name).ok_or(Gap::MissingInput)?;
                let bytes = external.get(name).ok_or(Gap::MissingInput)?.as_slice();
                if format!("{:x}", Sha256::digest(bytes)) != *expected {
                    return Err(Gap::ContentMismatch);
                }
                bytes
            };
            let digest: DigestId = Sha256::digest(bytes).into();
            bindings.push((name, source.map(|f| (&f.slot, &f.path)), digest));
            visible.insert(name.clone(), bytes);
        }
        if self.span.is_empty() || visible.get(&self.declaration)
            .and_then(|bytes| bytes.get(self.span.clone())).is_none()
        {
            return Err(Gap::InvalidBoundary);
        }
        let canonical = serde_json::to_vec(&(
            "triai-isolated-plan/1", snapshot.fingerprint(), self.kind, &self.target,
            &self.declaration, self.span.start, self.span.end, &self.conditions,
            &self.environment, bindings,
        )).map_err(|_| Gap::Manifest)?;
        Ok(Plan { id: Sha256::digest(canonical).into(), request: self, manifest, visible })
    }
}

/// Only these bytes may cross into a fresh, networkless isolated execution.
/// Inputs and tool are immutable. Output must be isolated from future runs.
#[non_exhaustive]
pub struct Invocation<'a> {
    pub plan: DigestId,
    pub kind: Kind,
    pub image: &'a [u8],
    pub arguments: &'a [String],
    pub environment: &'a BTreeMap<String, String>,
    pub inputs: &'a BTreeMap<String, &'a [u8]>,
}

/// Trusted supervisor metadata, never decoded from guest stdout. The output
/// archive includes generated bytes, structural information and source maps.
#[derive(Debug)]
pub struct Receipt {
    pub run: DigestId,
    pub plan: DigestId,
    pub image: DigestId,
    pub reads: BTreeSet<String>,
    pub reads_closed: bool,
    pub output: Vec<u8>,
}

pub trait Sandbox {
    /// Start with no inherited paths, environment, sockets or authority.
    /// Fail closed if containment or supervisor attribution is unavailable.
    fn execute(&mut self, invocation: Invocation<'_>) -> Result<Receipt, Gap>;
}

/// A replay comparison describes this build only. It never grants runtime,
/// loader or live database observation authority.
#[derive(Debug)]
pub struct Execution {
    first: Receipt,
    replay: Result<Receipt, Gap>,
    gap: Option<Gap>,
}

impl Execution {
    pub fn first(&self) -> &Receipt { &self.first }
    pub fn replay(&self) -> Result<&Receipt, Gap> { self.replay.as_ref().map_err(|e| *e) }
    pub fn gap(&self) -> Option<Gap> { self.gap }
    pub fn reproducible(&self) -> bool { self.gap.is_none() }
}

impl Plan<'_> {
    pub fn id(&self) -> DigestId { self.id }

    pub fn run(
        &self,
        grant: Option<&Grant>,
        image: Option<&[u8]>,
        sandbox: Option<&mut dyn Sandbox>,
    ) -> Result<Execution, Gap> {
        let grant = grant.ok_or(Gap::Unauthorized)?;
        if grant.plan != self.id || self.request.environment != grant.environment {
            return Err(Gap::Unauthorized);
        }
        let image = image.filter(|b| !b.is_empty()).ok_or(Gap::MissingTool)?;
        let digest: DigestId = Sha256::digest(image).into();
        if digest != grant.image {
            return Err(Gap::ContentMismatch);
        }
        let sandbox = sandbox.ok_or(Gap::IsolationUnavailable)?;
        let mut execute = || {
            let receipt = sandbox.execute(Invocation {
                plan: self.id,
                kind: self.request.kind,
                image,
                arguments: &self.manifest.arguments,
                environment: &self.request.environment,
                inputs: &self.visible,
            })?;
            if receipt.plan != self.id || receipt.image != digest {
                return Err(Gap::InvalidReceipt);
            }
            Ok(receipt)
        };
        let closed = |receipt: &Receipt| {
            receipt.reads_closed && receipt.reads.is_subset(&self.manifest.requested)
        };
        let first = execute()?;
        // An open trace is still a historical artifact. Do not issue another
        // execution or allow it to qualify as a reusable result.
        let replay = if closed(&first) { execute() } else { Err(Gap::OpenReads) };
        let gap = match &replay {
            Err(error) => Some(*error),
            Ok(second) if second.run == first.run => Some(Gap::InvalidReceipt),
            Ok(second) if !closed(second) => Some(Gap::OpenReads),
            Ok(second) if second.output != first.output || second.reads != first.reads =>
                Some(Gap::DivergentReplay),
            Ok(_) => None,
        };
        Ok(Execution { first, replay, gap })
    }
}

#[cfg(target_os = "linux")]
pub mod supervisor;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub mod wasi;
