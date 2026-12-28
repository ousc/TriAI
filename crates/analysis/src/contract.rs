//! Trusted host boundary between a locked workspace and a language adapter.
//! The host chooses the input, producer and file. Adapters can report partial
//! coverage, but cannot emit certificates, review decisions or runtime events.

use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, ops::Range, sync::LazyLock};
use triai_core::{SIGNATURES, package::Row, workspace::Snapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Cangjie,
    ArkTs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Language,
    Build,
    Documents,
    Runtime,
    Review,
    Certificate,
    Maintenance,
}

// Responsibility for emitting rows, not a classification of their contents.
// In particular a language adapter supplies anchors to the document adapter;
// only that adapter publishes the resulting document-to-code links.
pub fn owner(name: &str) -> Option<Owner> {
    match name {
        "adjacentStmt" | "annotation" | "assignVar" | "baseClause" | "bodyScope" | "branchArm"
        | "callArity" | "calleeName" | "childAt" | "declKind" | "enclosing" | "feature"
        | "formalArity" | "formalAt" | "handler" | "headToken" | "jumpTo" | "labelDef"
        | "lexical" | "memberUse" | "operandAt" | "rangeAt" | "receiverAt" | "returnSlot"
        | "scopeFile" | "spelling" | "syntaxChild" | "tokenRole" | "typeArgs" | "typeParameter"
        | "allocation" | "concrete" | "exitOf" | "expects" | "exported" | "fallsThrough"
        | "foreignSig" | "inputOf" | "instanceArg" | "literalType" | "occurrenceKey"
        | "operand" | "outputOf" | "parameterType" | "pureRole" | "raises" | "renderedType"
        | "sameType" | "scopeLink" | "sealedType" | "singletonObject" | "slotKey"
        | "staticMethod" | "typeDecl" | "typeVariable" | "unconditional" => Some(Owner::Language),
        "asOf" | "attributeAt" | "baseline" | "buildPath" | "category" | "enabledIn" | "fileIn"
        | "manifestAt" | "memberOf" | "optionAt" | "packageRepo" | "parentAt" | "picked"
        | "proposed" | "refAt" | "releaseNo" | "requires" | "requiresFlag" | "rootModule"
        | "snapshotBuild" | "targetUnit" | "treeOf" | "validTarget" | "weights" | "byteSize"
        | "exposed" => Some(Owner::Build),
        "exampleSite" | "linkToken" | "rangeAtDoc" | "sectionAnchor" | "textRef" | "annotates"
        | "clauseSpan" | "contractRow" | "directQuote" | "docRange" | "expectsEffect"
        | "normative" | "postCase" | "preCase" | "quotedAt" | "replacement" | "subjectOf" => {
            Some(Owner::Documents)
        }
        "accepts" | "captured" | "correlation" | "coveredInstance" | "debugOrigin"
        | "descriptor" | "emits" | "endpointSpec" | "eventKey" | "eventRow" | "exportSig"
        | "fieldMapping" | "fieldSlot" | "gateValue" | "inDeployment" | "instanceBuild"
        | "loaded" | "observation" | "parentInput" | "protocolTag" | "readRegion"
        | "recordBody" | "regionOwner" | "route" | "writeRegion" | "readsField" | "sendsField" => {
            Some(Owner::Runtime)
        }
        "closedGroup"
        | "completeCandidates"
        | "completeDocRefs"
        | "completeDomain"
        | "completeOccurrenceMap"
        | "completeRanges"
        | "completeScope"
        | "fullCapture" => Some(Owner::Certificate),
        "probe" | "queryStep" | "rangeKey" | "tracks" => Some(Owner::Maintenance),
        "adopted" | "arguesAgainst" | "considered" | "decisionObject" | "dependsOn"
        | "envelope" | "judgement" | "mappingRecord" | "migrationAdvice" | "premise"
        | "reasonStatement" | "ruleHead" | "scopeOf" | "statement" | "verification"
        | "candidateAt" | "candidateItem" | "failedTask" | "finished" | "pending" | "published"
        | "rejected" | "tagAt" | "taskInput" => Some(Owner::Review),
        _ => None,
    }
}

static ARITY: LazyLock<BTreeMap<&str, usize>> = LazyLock::new(|| {
    SIGNATURES
        .lines()
        .map(|line| {
            let (name, args) = line.split_once('(').expect("catalog signature");
            (name, args.split(',').count())
        })
        .collect()
});

pub struct Input<'a> {
    pub workspace: &'a Snapshot,
    /// None selects the root. A dependency is always selected by its slot.
    pub slot: Option<&'a str>,
    pub target: &'a str,
    pub language: Language,
    pub path: &'a [u8],
    pub bytes: &'a [u8],
    pub producer: &'a str,
    pub version: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub workspace_fingerprint: String,
    pub slot: Option<String>,
    pub revision: String,
    pub target: String,
    pub language: Language,
    pub path: Vec<u8>,
    pub digest: [u8; 32],
    pub producer: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub span: Range<usize>,
    pub message: String,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Report {
    /// Spans point into the exact archived input, before any text conversion.
    pub facts: Vec<(Row, Range<usize>)>,
    pub diagnostics: Vec<Diagnostic>,
    /// Claimed byte coverage, never a proof of scope completeness.
    pub covered: Vec<Range<usize>>,
}

pub trait Analyzer {
    fn analyze(&self, input: &Input<'_>) -> Report;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    MissingProducer,
    MissingTarget,
    InvalidPath,
    UnknownSlot,
    InvalidSpan,
    UnknownPredicate(String),
    WrongArity(String),
    Unauthorized(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Checked {
    origin: Origin,
    report: Report,
}

impl Checked {
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
    pub fn report(&self) -> &Report {
        &self.report
    }
}

impl Input<'_> {
    pub fn run(&self, adapter: &dyn Analyzer) -> Result<Checked, Error> {
        if self.producer.trim().is_empty() || self.version.trim().is_empty() {
            return Err(Error::MissingProducer);
        }
        if self.target.trim().is_empty() {
            return Err(Error::MissingTarget);
        }
        if self.path.contains(&0)
            || self
                .path
                .split(|b| *b == b'/')
                .any(|p| p.is_empty() || p == b".." || p == b".")
        {
            return Err(Error::InvalidPath);
        }
        let revision = match self.slot {
            None => self.workspace.root(),
            Some(slot) => self.workspace.dependency(slot).ok_or(Error::UnknownSlot)?,
        };
        let report = adapter.analyze(self);
        for ((name, args), _) in &report.facts {
            let arity = ARITY
                .get(name.as_str())
                .ok_or_else(|| Error::UnknownPredicate(name.clone()))?;
            if *arity != args.len() {
                return Err(Error::WrongArity(name.clone()));
            }
            if owner(name) != Some(Owner::Language) {
                return Err(Error::Unauthorized(name.clone()));
            }
        }
        for span in report
            .covered
            .iter()
            .chain(report.diagnostics.iter().map(|d| &d.span))
            .chain(report.facts.iter().map(|(_, r)| r))
        {
            if self.bytes.get(span.clone()).is_none() {
                return Err(Error::InvalidSpan);
            }
        }
        Ok(Checked {
            origin: Origin {
                workspace_fingerprint: self.workspace.fingerprint(),
                slot: self.slot.map(str::to_owned),
                revision: revision.commit.clone(),
                target: self.target.into(),
                language: self.language,
                path: self.path.to_vec(),
                digest: Sha256::digest(self.bytes).into(),
                producer: self.producer.into(),
                version: self.version.into(),
            },
            report,
        })
    }
}

pub mod location;
#[cfg(test)]
mod tests;
