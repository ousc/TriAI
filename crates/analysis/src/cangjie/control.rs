use crate::{
    compiler::{Archive, bridge::Accepted, delivery::{self, Kind, Pinned, Sidecar}},
    contract::{Language, Report},
    projection::Error,
    publish::{Capture, Key},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::package::{Nat, identity_key};

pub fn project(
    archive: &Archive,
    source: &str,
    sidecar: &[u8],
    target: Nat,
    file: Nat,
) -> Result<Report, Error> {
    crate::control::project(Language::Cangjie, archive, source, sidecar, target, file)
}

type ResultCfg<T> = Result<T, Error>;

/// Supplied by the build coordinator independently of the IR. Target denotes
/// a single function graph, never a file-wide union of unrelated exits.
#[derive(serde::Serialize)]
pub struct Binding {
    pub invocation: [u8; 32],
    pub report: [u8; 32],
    pub ir: [u8; 32],
    pub linkage: String,
    pub declaration: Range<usize>,
    pub filename: String,
    pub directory: String,
    pub target: Key,
    pub file: Key,
}

struct DebugInfo<'a> {
    metadata: BTreeMap<&'a str, &'a str>,
    lines: Vec<usize>,
    source: &'a str,
    subprogram: &'a str,
    file: &'a str,
}

fn field<'a>(record: &'a str, name: &str) -> ResultCfg<&'a str> {
    let (_, body) = record.split_once('(').ok_or(Error::InvalidBytes)?;
    let body = body.strip_suffix(')').ok_or(Error::InvalidBytes)?;
    let mut start = 0;
    let mut quoted = false;
    let mut result = None;
    for (i, ch) in body.char_indices().chain([(body.len(), ',')]) {
        if ch == '"' { quoted = !quoted; }
        if ch != ',' || quoted { continue; }
        if let Some((key, value)) = body[start..i].trim().split_once(": ")
            && key == name && (value.is_empty() || result.replace(value).is_some())
        { return Err(Error::InvalidBytes); }
        start = i + 1;
    }
    if quoted { return Err(Error::InvalidBytes); }
    result.ok_or(Error::InvalidBytes)
}

fn quoted<'a>(record: &'a str, name: &str) -> ResultCfg<&'a str> {
    field(record, name)?.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
        .filter(|v| !v.contains(['"', '\\'])).ok_or(Error::InvalidBytes)
}

fn number(record: &str, name: &str) -> ResultCfg<usize> {
    field(record, name)?.parse().map_err(|_| Error::InvalidSpan)
}

fn debug(line: &str) -> ResultCfg<&str> {
    let (_, rest) = line.split_once("!dbg ").ok_or(Error::InvalidSpan)?;
    rest.split([',', ' ']).next().filter(|v| v.starts_with('!')).ok_or(Error::InvalidSpan)
}

impl<'a> DebugInfo<'a> {
    fn load(ir: &'a str, source: &'a str, binding: &Binding, header: &'a str,
        archive: &Archive) -> ResultCfg<Self>
    {
        let mut metadata = BTreeMap::new();
        for line in ir.lines().filter(|l| l.starts_with('!')) {
            let Some((id, value)) = line.split_once(" = ") else { continue };
            if metadata.insert(id, value.strip_prefix("distinct ").unwrap_or(value)).is_some() {
                return Err(Error::Inconsistent);
            }
        }
        let subprogram = debug(header)?;
        let sub = *metadata.get(subprogram).ok_or(Error::InvalidSpan)?;
        if !sub.starts_with("!DISubprogram(") { return Err(Error::InvalidSpan); }
        let file = field(sub, "file")?;
        let owner = *metadata.get(file).ok_or(Error::InvalidSpan)?;
        if !owner.starts_with("!DIFile(") || quoted(owner, "filename")? != binding.filename
            || quoted(owner, "directory")? != binding.directory
        { return Err(Error::Stale); }
        let name = quoted(sub, "name")?;
        let span = &binding.declaration;
        if source.get(span.clone()) != Some(name) || name.is_empty()
            || archive.report.symbols.iter().filter(|s| &s.span == span && s.name == name).count() != 1
            || number(sub, "line")? != source[..span.start].bytes().filter(|b| *b == b'\n').count() + 1
        { return Err(Error::Stale); }
        let lines = std::iter::once(0).chain(source.match_indices('\n').map(|(p, _)| p + 1)).collect();
        Ok(Self { metadata, lines, source, subprogram, file })
    }

    fn location(&self, line: &str) -> ResultCfg<Range<usize>> {
        let location = *self.metadata.get(debug(line)?).ok_or(Error::InvalidSpan)?;
        if !location.starts_with("!DILocation(") || location.contains("inlinedAt:") {
            return Err(Error::InvalidSpan);
        }
        let mut scope = field(location, "scope")?;
        for _ in 0..128 {
            if scope == self.subprogram { break; }
            let parent = *self.metadata.get(scope).ok_or(Error::InvalidSpan)?;
            if !(parent.starts_with("!DILexicalBlock(") || parent.starts_with("!DILexicalBlockFile("))
                || (parent.contains("file: ") && field(parent, "file")? != self.file)
            { return Err(Error::InvalidSpan); }
            scope = field(parent, "scope")?;
        }
        if scope != self.subprogram { return Err(Error::InvalidSpan); }
        let row = number(location, "line")?.checked_sub(1).ok_or(Error::InvalidSpan)?;
        let col = number(location, "column")?.checked_sub(1).ok_or(Error::InvalidSpan)?;
        let lo = self.lines.get(row).and_then(|n| n.checked_add(col)).ok_or(Error::InvalidSpan)?;
        let end = self.lines.get(row + 1).copied().unwrap_or(self.source.len());
        let first = self.source.get(lo..end).and_then(|s| s.chars().next())
            .filter(|c| !c.is_whitespace()).ok_or(Error::InvalidSpan)?;
        // Only the exact source point is known, never the entire statement.
        Ok(lo..lo + first.len_utf8())
    }
}

enum Transfer<'a> {
    Next,
    Jump(&'a str),
    Branch(&'a str, &'a str),
    Invoke(&'a str, &'a str),
    Return,
    Resume,
    Stop,
}

pub(super) struct Op<'a> {
    pub(super) span: Range<usize>,
    pub(super) instruction: &'a str,
    transfer: Transfer<'a>,
}

fn label(name: &str) -> ResultCfg<&str> {
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-$".contains(&b)) {
        Ok(name)
    } else { Err(Error::InvalidBytes) }
}

fn successors(line: &str) -> ResultCfg<Vec<&str>> {
    line.split("label %").skip(1).map(|token| {
        label(token.split([',', ' ']).next().ok_or(Error::InvalidBytes)?)
    }).collect()
}

fn instructions<'a>(body: &[&'a str], debug: &DebugInfo<'_>)
    -> ResultCfg<(Vec<Op<'a>>, BTreeMap<&'a str, usize>)>
{
    let mut labels = BTreeMap::new();
    let mut ops = Vec::new();
    let mut terminated = false;
    let mut entered = false;
    let mut lines = body.iter().copied();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') { continue; }
        if let Some((name, _)) = line.split_once(':').filter(|(s, _)| !s.contains(' ')) {
            if (entered && !terminated) || labels.insert(label(name)?, ops.len()).is_some() {
                return Err(Error::Inconsistent);
            }
            entered = true;
            terminated = false;
            continue;
        }
        if terminated || ops.len() >= 100_000 { return Err(Error::Inconsistent); }
        entered = true;
        let inst = line.split_once(" = ").map_or(line, |(_, rhs)| rhs);
        let opcode = inst.split_ascii_whitespace().next().ok_or(Error::InvalidBytes)?;
        let mut at = line;
        let transfer = match opcode {
            "ret" => Transfer::Return,
            "resume" => Transfer::Resume,
            "unreachable" => Transfer::Stop,
            "br" => match successors(inst)?.as_slice() {
                &[dest] if inst.starts_with("br label ") => Transfer::Jump(dest),
                &[a, b] if inst.starts_with("br i1 ") => Transfer::Branch(a, b),
                _ => return Err(Error::InvalidBytes),
            },
            "invoke" => {
                if !inst.contains(" to label ") {
                    at = lines.next().ok_or(Error::InvalidBytes)?.trim();
                    if !at.starts_with("to label ") { return Err(Error::InvalidBytes); }
                }
                let [normal, exceptional] = <[&str; 2]>::try_from(successors(at)?)
                    .map_err(|_| Error::InvalidBytes)?;
                if !at.contains(" unwind label ") { return Err(Error::InvalidBytes); }
                Transfer::Invoke(normal, exceptional)
            }
            "switch" | "indirectbr" | "callbr" | "catchswitch" | "catchret" | "cleanupret" =>
                return Err(Error::Inconsistent),
            // Ordinary instructions with an exact debug point. No inferred
            // exceptional continuation for call; only invoke defines one.
            "call" if line.contains("!dbg ") && !inst.contains("@llvm.dbg.")
                && !inst.contains("@\"llvm.dbg.") => Transfer::Next,
            "icmp" | "fcmp" | "load" | "store" | "add" | "sub" | "mul" | "select" | "phi"
                if line.contains("!dbg ") => Transfer::Next,
            _ => continue,
        };
        terminated = !matches!(&transfer, Transfer::Next);
        ops.push(Op { span: debug.location(at)?, instruction: line, transfer });
    }
    if !terminated || ops.is_empty() { return Err(Error::Inconsistent); }
    Ok((ops, labels))
}

fn body<'a>(ir: &'a str, linkage: &str) -> ResultCfg<(&'a str, Vec<&'a str>)> {
    if linkage.is_empty() || linkage.len() > 4096 || linkage.contains(['"', '\\', '\n', '\r']) {
        return Err(Error::InvalidBytes);
    }
    let unquoted = format!("@{linkage}(");
    let quoted = format!("@\"{linkage}\"(");
    let mut lines = ir.lines();
    let mut function = None;
    while let Some(header) = lines.next() {
        if !header.starts_with("define ") { continue; }
        let Some((_, rest)) = header.split_once('@') else { return Err(Error::InvalidBytes) };
        if !rest.starts_with(&unquoted[1..]) && !rest.starts_with(&quoted[1..]) { continue; }
        if !header.ends_with('{') || function.is_some() { return Err(Error::Inconsistent); }
        let mut block = Vec::new();
        loop {
            let line = lines.next().ok_or(Error::InvalidBytes)?;
            if line.trim() == "}" { break; }
            if line.starts_with("define ") || block.len() >= 500_000 { return Err(Error::InvalidBytes); }
            block.push(line);
        }
        function = Some((header, block));
    }
    function.ok_or(Error::Inconsistent)
}

pub(super) struct Graph<'a> {
    pub(super) header: &'a str,
    pub(super) ops: Vec<Op<'a>>,
    labels: BTreeMap<&'a str, usize>,
    scope: String,
}

impl Graph<'_> {
    pub(super) fn key(&self, kind: &str, name: &str) -> Key {
        (kind.into(), identity_key(&["cangjie-llvm/1", self.scope.as_str(), name]))
    }
}

pub(super) fn graph<'a>(archive: &Archive, source: &str, bytes: &'a [u8], bind: &Binding)
    -> ResultCfg<Graph<'a>>
{
    if bytes.len() > 64 * 1024 * 1024 || bytes.contains(&0) { return Err(Error::InvalidBytes); }
    if archive.language != Language::Cangjie { return Err(Error::WrongLanguage); }
    if !archive.report.success { return Err(Error::FailedCompilation); }
    if bind.ir != <[u8; 32]>::from(Sha256::digest(bytes))
        || bind.invocation != archive.invocation.fingerprint()
        || bind.report != <[u8; 32]>::from(Sha256::digest(&archive.raw))
        || archive.invocation.source_digest != <[u8; 32]>::from(Sha256::digest(source.as_bytes()))
        || bind.target == bind.file || bind.filename.is_empty()
    { return Err(Error::Stale); }
    let ir = std::str::from_utf8(bytes).map_err(|_| Error::InvalidBytes)?;
    let (header, lines) = body(ir, &bind.linkage)?;
    let debug = DebugInfo::load(ir, source, bind, header, archive)?;
    let (ops, labels) = instructions(&lines, &debug)?;
    let scope = format!("{:x}", Sha256::digest(serde_json::to_vec(bind).map_err(|_| Error::InvalidBytes)?));
    Ok(Graph { header, ops, labels, scope })
}

/// Produce only the existing typed sidecar. Debug locations must be for the
/// selected source function; synthetic joins alone have a zero-width anchor.
fn lower(archive: &Archive, source: &str, bytes: &[u8], bind: &Binding)
    -> ResultCfg<(Vec<u8>, BTreeMap<Nat, Key>)>
{
    let graph = graph(archive, source, bytes, bind)?;
    let ops = &graph.ops;
    let labels = &graph.labels;
    let key = |kind: &str, name: &str| graph.key(kind, name);
    let mut dict = BTreeMap::from([(Nat::from(1), bind.target.clone()), (Nat::from(2), bind.file.clone())]);
    let local = |i: usize| i as u64 + 256;
    let address = |label: &str| labels.get(label).copied().map(local).ok_or(Error::Inconsistent);
    let exits: Vec<_> = ops.iter().enumerate().filter_map(|(i, op)|
        matches!(op.transfer, Transfer::Return | Transfer::Resume).then_some(i)).collect();
    let explicit = match exits.as_slice() {
        [one] if matches!(ops[*one].transfer, Transfer::Return) => Some(*one),
        _ => None,
    };
    let exit = local(explicit.unwrap_or(ops.len()));
    let mut events = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        let id = local(index);
        dict.insert(Nat::from(id), key("operation", &index.to_string()));
        let mut handlers = Vec::<[u64; 2]>::new();
        let (role, transfer): (u64, Value) = match &op.transfer {
            Transfer::Next => (1901, json!({"Next":local(index + 1)})),
            Transfer::Jump(name) => {
                let destination = address(name)?;
                let label = destination + 200_000;
                dict.insert(Nat::from(label), key("label", name));
                (1902, json!({"Jump":{"label":label, "destination":destination}}))
            }
            Transfer::Branch(yes, no) => (1903, json!({"Arms":[address(yes)?, address(no)?]})),
            Transfer::Invoke(normal, unwind) => {
                // An exceptional transfer at this call, not an inferred
                // exception class. The landing pad can dispatch further.
                let exceptional = id + 400_000;
                dict.insert(Nat::from(exceptional), key("unwind", &index.to_string()));
                handlers.push([exceptional, address(unwind)?]);
                (1904, json!({"Arms":[address(normal)?]}))
            }
            Transfer::Return if explicit == Some(index) => (1905, json!({"Exit":{"synthetic":false}})),
            Transfer::Return => (1906, json!("Return")),
            Transfer::Resume => (1907, json!({"Arms":[exit]})),
            Transfer::Stop => (1908, json!("Stop")),
        };
        events.push(json!({"span":op.span, "event":{
            "op":id, "role":role, "transfer":transfer, "handlers":handlers
        }}));
    }
    // Multiple returns, outward unwinding and nonterminating graphs share
    // exactly one artificial exit. No edge is introduced for unreachable.
    if explicit.is_none() {
        dict.insert(Nat::from(exit), key("operation", "synthetic-exit"));
        let point = bind.declaration.end;
        events.push(json!({"span":point..point, "event":{
            "op":exit, "role":1909, "transfer":{"Exit":{"synthetic":true}}
        }}));
    }
    if dict.values().collect::<BTreeSet<_>>().len() != dict.len() { return Err(Error::Inconsistent); }
    let raw = serde_json::to_vec(&json!({"invocation":bind.invocation, "report":bind.report,
        "events":events})).map_err(|_| Error::InvalidBytes)?;
    Ok((raw, dict))
}

/// Accept separately attested LLVM textual output from the same build as
/// the semantic dump. Neither a repository-supplied IR file nor a matching
/// hash is a grant. Recheck the exact sidecar and dictionary at delivery.
pub fn deliver_llvm(
    pinned: &Pinned<'_>, accepted: &Accepted, source: &str, ir: &[u8], binding: &Binding,
    authorize: impl FnOnce(&Archive, &Binding, &[u8], &Sidecar<'_>) -> bool,
) -> Result<delivery::Delivery, delivery::Error> {
    let archive = accepted.archive();
    let (raw, dictionary) = lower(archive, source, ir, binding).map_err(delivery::Error::Projection)?;
    let sidecar = Sidecar {
        kind: Kind::Control { target: 1.into(), file: 2.into() },
        raw: &raw, dictionary: &dictionary,
    };
    let mut result = pinned.project(accepted, sidecar, |a, side| authorize(a, binding, ir, side))?;
    let receipt = serde_json::to_vec(&("cangjie-llvm/1", binding,
        <[u8; 32]>::from(Sha256::digest(&raw)))).map_err(|_| delivery::Error::Stale)?;
    for (name, bytes) in [("llvm-ir", ir.to_vec()), ("llvm-binding", receipt)] {
        let hash = format!("{:x}", Sha256::digest(&bytes));
        result.captures.push(Capture {
            object: ("compiler".into(), identity_key(&[name, &archive.invocation.workspace_fingerprint,
                &archive.invocation.source_key, &hash])),
            bytes, producer: archive.invocation.producer.clone(),
            version: archive.invocation.version.clone(), facts: Vec::new(),
        });
    }
    Ok(result)
}
