//! Replay protobuf FileDescriptorProto JSON, an explicit serializer binding
//! and independently sourced operand spans. Number and spelling never suffice
//! for crossing a version boundary. R33 still decides route feasibility.
use super::{Error, Nat, Report, Row};
use crate::{publish::Key, runtime::Binding};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use triai_core::package::{Identity, Package, identity_key};

const INVALID: Error = Error::Invalid("unbound wire field");
const FORMAT: &str = "triai-protobuf-fields/1";
type Result<T> = std::result::Result<T, Error>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    syntax: String,
    package: String,
    message_type: Vec<Message>,
}

#[derive(Deserialize)]
struct Message {
    name: String,
    #[serde(default)]
    field: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    number: u32,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accessor {
    /// These keys are the compiler's serialized parcel and member identities.
    value: Key,
    field: Key,
    tag: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    endpoint: Key,
    version: String,
    descriptor_sha256: String,
    message: String,
    accessors: Vec<Accessor>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// Exact OpenAPI operation identity, including service and API version.
    operation: Key,
    sender: Endpoint,
    receiver: Endpoint,
    /// Directed pairs of protobuf field numbers in this versioned mapping.
    mappings: Vec<[u32; 2]>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    write: bool,
    tag: u32,
    operation: Key,
    source: [u8; 32],
    start: usize,
    end: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    format: String,
    sender: String,
    receiver: String,
    config: String,
    sites: Vec<Site>,
    dictionary: Vec<Identity>,
}

struct Schema {
    protocol: Key,
    group: Key,
    slots: BTreeMap<u32, Key>,
}

fn ident(value: &str) -> bool {
    !value.is_empty() && value.len() <= 255 && value.bytes().enumerate().all(|(i,c)|
        c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit())
}

fn scope_keys(operation: &Key, version: &str, descriptor_sha256: &str, message: &str) -> (Key,Key) {
    let scope = identity_key(&[operation.1.as_str(),version,descriptor_sha256]);
    let group = identity_key(&[scope.as_str(),message]);
    (("~runtime-wire-protocol".into(), scope), ("~runtime-wire-message".into(), group))
}

fn field_key(group: &Key, number: u32, name: &str, kind: &str) -> Key {
    ("~runtime-wire-field".into(), identity_key(&[group.1.as_str(),&number.to_string(),name,kind]))
}

/// Canonical lookup keys for an already validated operation and descriptor.
/// Constructing an identity grants no authority to emit a slot or mapping.
pub fn keys(operation: &Key, version: &str, descriptor_sha256: &str, message: &str,
    number: u32, name: &str, kind: &str) -> (Key,Key,Key)
{
    let (protocol, group) = scope_keys(operation,version,descriptor_sha256,message);
    let field = field_key(&group,number,name,kind);
    (protocol,group,field)
}

fn schema(raw: &str, operation: &Key, endpoint: &Endpoint) -> Result<Schema> {
    if raw.len() > 4*1024*1024 || endpoint.version.trim().is_empty()
        || endpoint.version.trim() != endpoint.version || endpoint.version.len() > 256
        || endpoint.descriptor_sha256 != format!("{:x}", Sha256::digest(raw.as_bytes()))
    { return Err(INVALID); }
    let doc: Descriptor = serde_json::from_str(raw).map_err(|_| INVALID)?;
    if doc.syntax != "proto3" || !doc.package.split('.').all(ident) { return Err(INVALID); }
    let mut seen = BTreeSet::new();
    let mut selected = None;
    for message in doc.message_type {
        if !ident(&message.name) || !seen.insert(message.name.clone()) { return Err(INVALID); }
        if format!("{}.{}", doc.package, message.name) == endpoint.message { selected = Some(message); }
    }
    let message = selected.ok_or(INVALID)?;
    let (protocol,group) = scope_keys(operation,&endpoint.version,&endpoint.descriptor_sha256,&endpoint.message);
    let mut slots = BTreeMap::new();
    let mut names = BTreeSet::new();
    if message.field.len() > 4096 { return Err(INVALID); }
    for f in message.field {
        if !(1..=536_870_911).contains(&f.number) || (19000..=19999).contains(&f.number)
            || !ident(&f.name) || !names.insert(f.name.clone())
            || !matches!(f.kind.as_str(), "TYPE_DOUBLE" | "TYPE_FLOAT" | "TYPE_INT64" | "TYPE_UINT64"
                | "TYPE_INT32" | "TYPE_FIXED64" | "TYPE_FIXED32" | "TYPE_BOOL" | "TYPE_STRING"
                | "TYPE_MESSAGE" | "TYPE_BYTES" | "TYPE_UINT32" | "TYPE_ENUM" | "TYPE_SFIXED32"
                | "TYPE_SFIXED64" | "TYPE_SINT32" | "TYPE_SINT64")
        { return Err(INVALID); }
        let key = field_key(&group,f.number,&f.name,&f.kind);
        if slots.insert(f.number, key).is_some() { return Err(INVALID); }
    }
    Ok(Schema { protocol, group, slots })
}

struct Model {
    config: Config,
    sender: Schema,
    receiver: Schema,
}

impl Archive {
    fn model(&self) -> Result<Model> {
        if self.format != FORMAT || self.config.len() > 1024*1024 || self.sites.len() > 16384 {
            return Err(INVALID);
        }
        let config: Config = serde_json::from_str(&self.config).map_err(|_| INVALID)?;
        if config.operation.0 != "~runtime-rpc-operation" || config.operation.1.len() > 4096
            || config.sender.message.len() > 1024 || config.receiver.message.len() > 1024
            || config.mappings.len() > 16384
            || config.sender.endpoint == config.receiver.endpoint
        { return Err(INVALID); }
        let sender = schema(&self.sender, &config.operation, &config.sender)?;
        let receiver = schema(&self.receiver, &config.operation, &config.receiver)?;
        let mut mapped = BTreeSet::new();
        for &[a,b] in &config.mappings {
            if !sender.slots.contains_key(&a) || !receiver.slots.contains_key(&b)
                || !mapped.insert((a,b)) { return Err(INVALID); }
        }
        for (endpoint, desc) in [(&config.sender, &sender), (&config.receiver, &receiver)] {
            let mut pairs = BTreeSet::new();
            for a in &endpoint.accessors {
                if !desc.slots.contains_key(&a.tag) || !pairs.insert((&a.value, &a.field)) {
                    return Err(INVALID);
                }
            }
        }
        Ok(Model { config, sender, receiver })
    }
}

impl Model {
    fn keys(&self) -> BTreeSet<Key> {
        let mut keys = BTreeSet::from([self.config.operation.clone(),
            self.config.sender.endpoint.clone(), self.config.receiver.endpoint.clone()]);
        for schema in [&self.sender, &self.receiver] {
            keys.insert(schema.protocol.clone());
            keys.insert(schema.group.clone());
            keys.extend(schema.slots.values().cloned());
        }
        keys
    }

    fn rows(&self, archive: &Archive, endpoints: Option<(&Report, &[Binding])>) -> Result<Vec<Row>> {
        let mut map = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for (id, kind, key) in &archive.dictionary {
            if !seen.insert(id) || map.insert((kind.clone(), key.clone()), id.clone()).is_some() {
                return Err(INVALID);
            }
        }
        if !map.keys().eq(self.keys().iter()) { return Err(INVALID); }
        let mut rows = BTreeSet::new();
        for desc in [&self.sender, &self.receiver] {
            rows.insert(("recordBody".into(), vec![map[&desc.protocol].clone(), map[&desc.group].clone()]));
            for (&number, field) in &desc.slots {
                rows.insert(("fieldSlot".into(), vec![map[&desc.group].clone(),
                    Nat::from(number as u64), map[field].clone()]));
            }
        }
        let sender = &map[&self.config.sender.endpoint];
        let receiver = &map[&self.config.receiver.endpoint];
        if let Some((report, bindings)) = endpoints {
            for (endpoint, direction) in [(sender, 0u64), (receiver, 1u64)] {
                let mut matches = bindings.iter().filter(|b| b.annotation.1.first() == Some(endpoint));
                let bound = matches.next().ok_or(INVALID)?;
                let [_, attribute] = bound.annotation.1.as_slice() else { return Err(INVALID) };
                if matches.next().is_some() || bound.build != report.header().build
                    || bound.deployment != report.header().deployment
                    || !bound.protocol.contains(&("protocolTag".into(), vec![attribute.clone(),
                        map[&self.config.operation].clone(), Nat::from(direction)]))
                    || !matches!(bound.protocol.as_slice(), [_, (_, d), (_, e)]
                        if d.len() == 5 && e.len() == 5 && d[1..] == e[1..])
                { return Err(INVALID); }
            }
        }
        for &[a,b] in &self.config.mappings {
            rows.insert(("fieldMapping".into(), vec![sender.clone(), receiver.clone(),
                map[&self.sender.slots[&a]].clone(), map[&self.receiver.slots[&b]].clone()]));
        }
        for site in &archive.sites {
            if site.start >= site.end { return Err(INVALID); }
            if site.write {
                let field = self.sender.slots.get(&site.tag).ok_or(INVALID)?;
                rows.insert(("sendsField".into(), vec![sender.clone(), map[&self.sender.protocol].clone(),
                    map[field].clone()]));
            } else {
                let field = self.receiver.slots.get(&site.tag).ok_or(INVALID)?;
                rows.insert(("readsField".into(), vec![receiver.clone(), map[field].clone()]));
            }
        }
        Ok(rows.into_iter().collect())
    }

    fn sites(&self, package: &Package) -> Result<Vec<Site>> {
        let mut dictionary = BTreeMap::new();
        let mut reverse = BTreeMap::new();
        for (id,kind,raw) in &package.dictionary {
            let key = (kind.clone(), raw.clone());
            if dictionary.insert(key.clone(), id).is_some() || reverse.insert(id, key).is_some() {
                return Err(INVALID);
            }
        }
        let mut access = BTreeMap::new();
        for (write, endpoint) in [(true, &self.config.sender), (false, &self.config.receiver)] {
            let function = *dictionary.get(&endpoint.endpoint).ok_or(INVALID)?;
            for site in &endpoint.accessors {
                let value = *dictionary.get(&site.value).ok_or(INVALID)?;
                let field = *dictionary.get(&site.field).ok_or(INVALID)?;
                access.insert((function,write,value,field), site.tag);
            }
        }
        let mut owners = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        for (table,args) in &package.rows {
            if table != "enclosing" { continue; }
            let [op, endpoint] = args.as_slice() else { return Err(INVALID) };
            if owners.insert(op,endpoint).is_some_and(|old| old != endpoint) { ambiguous.insert(op); }
        }
        let objects: BTreeMap<_,_> = package.objects.iter().map(|(id, bytes)| (id, bytes)).collect();
        if objects.len() != package.objects.len() { return Err(INVALID); }
        let mut hashes = BTreeMap::new();
        let mut sites = BTreeSet::new();
        for ((table, args), object, start, end, _) in &package.sources {
            if table != "operand" { continue; }
            let [op, mode, value, field] = args.as_slice() else { return Err(INVALID) };
            let Some(&function) = owners.get(op) else { continue };
            if ambiguous.contains(op) { continue; }
            let write = mode == &Nat::from(1);
            if !write && mode != &Nat::from(0) { return Err(INVALID); }
            let Some(&tag) = access.get(&(function,write,value,field)) else { continue };
            // Compiler sidecars can attest the same row over an entire
            // report. Only a byte location inside an archived source blob
            // is a code site; never treat a sidecar as a source file.
            let triai_core::package::ObjectId::Number(blob) = object else { continue };
            let Some((kind, binding)) = reverse.get(blob) else { continue };
            if kind != "blob" { continue; }
            let bytes = *objects.get(object).ok_or(INVALID)?;
            let hash = *hashes.entry(object).or_insert_with(|| Sha256::digest(bytes));
            if *binding != identity_key(&[format!("{hash:x}")]) { return Err(INVALID); }
            let start = usize::try_from(&start.0).map_err(|_| INVALID)?;
            let end = usize::try_from(&end.0).map_err(|_| INVALID)?;
            if bytes.get(start..end).is_none_or(<[u8]>::is_empty) { return Err(INVALID); }
            let operation = reverse.get(op).ok_or(INVALID)?.clone();
            sites.insert(Site { write, tag, operation, source: hash.into(), start, end });
            if sites.len() > 16384 { return Err(INVALID); }
        }
        Ok(sites.into_iter().collect())
    }
}

pub struct Prepared {
    pub payload: Vec<u8>,
    pub dictionary: Vec<Identity>,
}

/// Both protocol strings are raw FileDescriptorProto JSON. Configuration is
/// a separately pinned, versioned codec manifest. It specifies language
/// identities, never a read/write outcome. The approved static package is
/// the only source of field effects. The same intern table serves RPC.
pub fn prepare(
    package: &Package, sender: &str, receiver: &str, config: &str,
    mut intern: impl FnMut(&Key) -> Option<Nat>,
) -> Result<Prepared> {
    let mut archive = Archive {
        format: FORMAT.into(), sender: sender.into(), receiver: receiver.into(), config: config.into(),
        sites: vec![], dictionary: vec![],
    };
    let model = archive.model()?;
    for key in model.keys() {
        let id = intern(&key).ok_or(INVALID)?;
        archive.dictionary.push((id,key.0,key.1));
    }
    archive.sites = model.sites(package)?;
    model.rows(&archive,None)?;
    let payload = serde_json::to_vec(&archive).map_err(|_| INVALID)?;
    if payload.len() > 24*1024*1024 { return Err(INVALID); }
    Ok(Prepared { payload, dictionary: archive.dictionary })
}

fn decode(report: &Report) -> Result<Archive> {
    if report.excerpt().len() > 24*1024*1024 { return Err(INVALID); }
    report.declaration()
}

pub(super) fn project(report: &Report) -> Result<Vec<Row>> {
    let archive = decode(report)?;
    archive.model()?.rows(&archive, None)
}

/// Called on attach and replay after local identities have been translated.
/// The original direction and operation are rechecked against the independent
/// RPC reports. A closed gate remains a separate negative result under R33.
pub(in crate::runtime) fn verify_projection(
    report: &Report, package: &Package, ids: &BTreeMap<Nat,Nat>, endpoints: &[Binding],
) -> Result<Vec<Row>> {
    let archive = decode(report)?;
    let model = archive.model()?;
    let dictionary: BTreeMap<_,_> = package.dictionary.iter()
        .map(|(id, kind, value)| (id, (kind, value))).collect();
    for (local, kind, value) in &archive.dictionary {
        let global = ids.get(local).ok_or(INVALID)?;
        if dictionary.get(global) != Some(&(kind,value)) { return Err(INVALID); }
    }
    if model.sites(package)? != archive.sites { return Err(INVALID); }
    model.rows(&archive,Some((report,endpoints)))
}
}
