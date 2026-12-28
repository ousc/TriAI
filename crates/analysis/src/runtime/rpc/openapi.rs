//! Source-bound RPC operations. The compiler owns annotation attachment;
//! the host pins the effective service configuration and decorator table.
//! This subset accepts a single explicit OpenAPI server and a literal path
//! argument. No default service, inferred direction or name-only join.
use super::{Binding, Endpoint, Error, Nat, Report};
use crate::{contract::Checked, publish::Key, runtime::Direction};
use serde::{Deserialize, Serialize, de::{MapAccess, Visitor}};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fmt, ops::Range};
use triai_core::package::{Identity, Package, Row, identity_key};

type Result<T> = std::result::Result<T, Error>;
type Id = [u8; 32];
const FORMAT: &str = "triai-openapi-rpc/1";
const INVALID: Error = Error::Invalid("unbound OpenAPI operation");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    decorator: String,
    direction: Direction,
    method: String,
}

/// Independent build-specific configuration. Its operation selects the
/// protocol declaration, not the endpoint path or verb.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    service: String,
    version: String,
    operation: String,
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
struct Document<'a> {
    openapi: String,
    info: Info,
    servers: Vec<Server>,
    #[serde(borrow)]
    paths: Unique<'a>,
}
#[derive(Deserialize)]
struct Info { version: String }
#[derive(Deserialize)]
struct Server { url: String }

struct Unique<'a>(BTreeMap<String, &'a RawValue>);
impl<'de: 'a, 'a> Deserialize<'de> for Unique<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self,D::Error> {
        struct Collect;
        impl<'s> Visitor<'s> for Collect {
            type Value = Unique<'s>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("unique OpenAPI keys")
            }
            fn visit_map<A: MapAccess<'s>>(self, mut map: A) -> std::result::Result<Self::Value,A::Error> {
                let mut entries = BTreeMap::new();
                while let Some((k,v)) = map.next_entry::<String,&'s RawValue>()? {
                    if entries.insert(k,v).is_some() { return Err(serde::de::Error::custom("duplicate key")); }
                }
                Ok(Unique(entries))
            }
        }
        d.deserialize_map(Collect)
    }
}

fn verb(method: &str) -> bool {
    matches!(method, "get"|"post"|"head"|"put"|"delete"|"patch"|"options"|"trace")
}

fn path(value: &str) -> bool {
    value.starts_with('/') && !value.contains("//")
        && !value.split('/').any(|s| matches!(s, "." | ".."))
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~{}".contains(&b))
}

fn declaration(source: &str, config: &Config) -> Result<(String,String,String)> {
    let doc: Document<'_> = serde_json::from_str(source).map_err(|_| INVALID)?;
    let mut version = doc.openapi.split('.');
    if version.next() != Some("3") || !matches!(version.next(), Some("0"|"1"))
        || version.next().is_none_or(|patch| patch.parse::<u32>().is_err())
        || version.next().is_some() || doc.info.version.trim().is_empty()
    { return Err(INVALID); }
    let [server] = doc.servers.as_slice() else { return Err(INVALID) };
    let host = server.url.strip_prefix("https://").or_else(|| server.url.strip_prefix("http://"))
        .ok_or(INVALID)?;
    if host.is_empty() || !host.bytes().all(|c| c.is_ascii_alphanumeric() || b".:-".contains(&c))
        || config.service != server.url || config.operation.trim().is_empty()
    { return Err(INVALID); }
    let mut operations = BTreeSet::new();
    let mut selected = None;
    for (route,item) in doc.paths.0 {
        if !path(&route) { return Err(INVALID); }
        let entries: Unique<'_> = serde_json::from_str(item.get()).map_err(|_| INVALID)?;
        for (method,operation) in entries.0 {
            if matches!(method.as_str(), "summary"|"description"|"parameters") { continue; }
            if !verb(&method) { return Err(INVALID); }
            let fields: Unique<'_> = serde_json::from_str(operation.get()).map_err(|_| INVALID)?;
            if fields.0.contains_key("servers") || fields.0.contains_key("$ref") { return Err(INVALID); }
            let Some(value) = fields.0.get("operationId") else { continue };
            let name: String = serde_json::from_str(value.get()).map_err(|_| INVALID)?;
            if name == config.operation { selected = Some((method.to_ascii_uppercase(), route.clone())); }
            if !operations.insert(name) { return Err(INVALID); }
        }
    }
    let (method,route) = selected.ok_or(INVALID)?;
    Ok((method,route,doc.info.version))
}

fn annotation<'a>(raw: &str, cfg: &'a Config) -> Result<(&'a Rule, String)> {
    let text = raw.trim().strip_prefix('@').ok_or(INVALID)?;
    let (name,call) = text.split_once('(').ok_or(INVALID)?;
    let route: String = serde_json::from_str(call.strip_suffix(')').ok_or(INVALID)?)
        .map_err(|_| INVALID)?;
    if !path(&route) || cfg.version.trim().is_empty() { return Err(INVALID); }
    let mut names = BTreeSet::new();
    let mut selected = None;
    for r in &cfg.rules {
        if !names.insert(&r.decorator) || !verb(&r.method.to_ascii_lowercase())
            || !r.decorator.split('.').all(|s| !s.is_empty()
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        { return Err(INVALID); }
        if r.decorator == name.trim_end() { selected = Some(r); }
    }
    Ok((selected.ok_or(INVALID)?,route))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    format: String,
    source: Id,
    span: Range<usize>,
    annotation: String,
    config: String,
    protocol: String,
    instance: Nat,
    endpoint: Nat,
    attribute: Nat,
    dictionary: Vec<Identity>,
}

struct Meaning {
    direction: Direction,
    operation: Key,
    descriptor: [Key;4],
    endpoint: [Key;4],
}

fn key(kind: &str, parts: &[&str]) -> Key {
    (format!("~runtime-rpc-{kind}"),identity_key(parts))
}

impl Archive {
    fn meaning(&self) -> Result<Meaning> {
        if self.format != FORMAT || self.span.end.checked_sub(self.span.start) != Some(self.annotation.len())
            || self.protocol.len() > 4*1024*1024 || self.config.len() > 65536 || self.annotation.len() > 8192
        { return Err(INVALID); }
        let cfg: Config = serde_json::from_str(&self.config).map_err(|_| INVALID)?;
        let (verb,path,version) = declaration(&self.protocol,&cfg)?;
        let (rule,actual) = annotation(&self.annotation,&cfg)?;
        let fields = |method: &str, path: &str, version: &str| [
            key("service", &[&cfg.service]), key("verb", &[method]),
            key("path", &[path]), key("version", &[version]),
        ];
        Ok(Meaning {
            direction: rule.direction,
            operation: key("operation", &[&cfg.service,&cfg.operation,&verb,&path,&version]),
            descriptor: fields(&verb,&path,&version),
            endpoint: fields(&rule.method.to_ascii_uppercase(),&actual,&cfg.version),
        })
    }
}

impl Meaning {
    fn keys(&self) -> BTreeSet<Key> {
        std::iter::once(&self.operation).chain(&self.descriptor).chain(&self.endpoint).cloned().collect()
    }
}

pub struct Prepared {
    /// Original protocol/configuration and exact decorator excerpt. Use
    /// this as the declaration report payload in Adapter::Rpc.
    pub payload: Vec<u8>,
    pub dictionary: Vec<Identity>,
    pub annotation: Row,
}

/// IDs here are local to the selected release's report dictionary. The host
/// provides the already checked language report and its own identity allocator.
pub fn prepare(language: &Checked, source: &[u8], instance: Nat, endpoint: Nat, attribute: Nat,
    protocol: &str, config: &str, mut intern: impl FnMut(&Key) -> Option<Nat>) -> Result<Prepared> {
    let digest = Id::from(Sha256::digest(source));
    if digest != language.origin().digest { return Err(INVALID); }
    let annotation = ("annotation".to_owned(),vec![endpoint.clone(),attribute.clone()]);
    let mut anchors = language.report().facts.iter().filter(|(row,_)| row == &annotation);
    let (_,span) = anchors.next().ok_or(INVALID)?;
    if anchors.next().is_some() { return Err(INVALID); }
    let text = std::str::from_utf8(source.get(span.clone()).ok_or(INVALID)?).map_err(|_| INVALID)?;
    let mut archive = Archive {
        format: FORMAT.to_owned(), source: digest, span: span.clone(), annotation: text.to_owned(),
        config: config.to_owned(), protocol: protocol.to_owned(), instance, endpoint, attribute,
        dictionary: Vec::new(),
    };
    let mut assigned = BTreeSet::from([archive.instance.clone(),archive.endpoint.clone(),archive.attribute.clone()]);
    for key in archive.meaning()?.keys() {
        let n = intern(&key).ok_or(INVALID)?;
        if !assigned.insert(n.clone()) { return Err(INVALID); }
        archive.dictionary.push((n,key.0,key.1));
    }
    let payload = serde_json::to_vec(&archive).map_err(|_| INVALID)?;
    Ok(Prepared { payload, dictionary: archive.dictionary, annotation })
}

fn decode(report: &Report) -> Result<Archive> {
    if report.excerpt().len() > 16*1024*1024 { return Err(INVALID); }
    report.declaration()
}

pub(super) fn project(report: &Report) -> Result<Binding> {
    let a = decode(report)?;
    let semantics = a.meaning()?;
    let mut keys = BTreeMap::new();
    let mut seen = BTreeSet::from([a.instance.clone(),a.endpoint.clone(),a.attribute.clone()]);
    for (n,kind,key) in a.dictionary {
        if !seen.insert(n.clone()) || keys.insert((kind,key),n).is_some() { return Err(INVALID); }
    }
    if !keys.keys().eq(semantics.keys().iter()) { return Err(INVALID); }
    let binding = Endpoint {
        endpoint: a.endpoint, instance: a.instance, attribute: a.attribute,
        operation: keys[&semantics.operation].clone(), direction: semantics.direction,
    };
    Ok(binding.bind(report, semantics.descriptor.map(|key| keys[&key].clone()),
        semantics.endpoint.map(|key| keys[&key].clone())))
}

/// After the release allocator resolves local IDs, recheck every semantic
/// identity and the compiler-owned source span against the static base.
/// A numeric-only inventory does not establish this binding.
pub fn verify_projection(report: &Report, p: &Package, ids: &BTreeMap<Nat,Nat>, row: &Row)
    -> Result<()> {
    let a = decode(report)?;
    if a.format != FORMAT || row.0 != "annotation"
        || !matches!(row.1.as_slice(), [endpoint, attribute]
            if ids.get(&a.endpoint) == Some(endpoint) && ids.get(&a.attribute) == Some(attribute))
    { return Err(INVALID); }
    for (n,kind,key) in a.dictionary {
        let global = ids.get(&n).ok_or(INVALID)?;
        if !p.dictionary.iter().any(|(id,k,v)| id == global && *k == kind && *v == key) {
            return Err(INVALID);
        }
    }
    let lo = Nat::from(a.span.start as u64);
    let hi = Nat::from(a.span.end as u64);
    if !p.sources.iter().any(|(fact,object,start,end,_)| fact == row && *start == lo && *end == hi
        && p.objects.iter().any(|(id,bytes)| id == object
            && bytes.get(a.span.clone()) == Some(a.annotation.as_bytes())
            && Id::from(Sha256::digest(bytes)) == a.source))
    { return Err(INVALID); }
    Ok(())
}
