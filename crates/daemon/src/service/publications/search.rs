//! The owner grants a single repository's release and source families in
//! desktop-search.json. No path, object, label or excerpt comes from that
//! file. Only intervals already authenticated in package.sources are read.
//! A mixed-repository package needs a finer-grained grant and is rejected.
use super::{Error, MAX_CURSORS, PAGE_SIZE, Policy, Request, Service, TTL, Viewer, failure, random_token};
use super::super::{Stamp, private_stamped};
use crate::repository_sync::port::search::{Hit, Query, excerpt, name, origin, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, time::Instant};
use triai_core::{package::{Nat, ObjectId, Package}, workspace::{Snapshot, snapshot::Publication}};
use triai_store::catalog::Catalog;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    workspace: String,
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    repository: String,
    release: String,
    digest: String,
    origins: BTreeSet<String>,
}

type Pin = (Stamp, [u8; 32]);
fn read(service: &Service<Policy>) -> Result<(Pin, Config), Error> {
    let path = service.root.join("desktop-search.json");
    if !service.policy.replay || path.symlink_metadata().map_err(|_| Error::Forbidden)?.len() > 1_048_576 {
        return Err(Error::Forbidden);
    }
    let (bytes, stamp) = private_stamped(&path)?;
    let config: Config = serde_json::from_slice(&bytes).map_err(|_| Error::Forbidden)?;
    let mut releases = BTreeSet::new();
    if config.workspace != service.policy.workspace || !(1..=256).contains(&config.entries.len())
        || config.entries.iter().any(|e| !name(&e.repository) || !name(&e.release)
            || e.origins.is_empty() || !e.origins.iter().all(|s| origin(s))
            || !releases.insert(e.release.clone()) || service.policy.approved.get(&e.release) != Some(&e.digest))
    { return Err(Error::Forbidden); }
    Ok(((stamp, Sha256::digest(bytes).into()), config))
}

struct Position {
    query: Query,
    offset: usize,
    expires: Instant,
    index: [u8;32],
}

#[derive(serde::Serialize)]
struct Rank { channel:String, generation:String, score:f64 }
struct Ranked {
    channels:Value,
    by_span:BTreeMap<(Nat,ObjectId,usize,usize),Rank>,
}
impl Ranked {
    fn empty()->Self {
        Self { channels:json!({"text":null,"vector":null}), by_span:BTreeMap::new() }
    }
    fn fingerprint(&self)->Result<[u8;32],Error> {
        let rows:Vec<_>=self.by_span.iter().collect();
        let bytes=serde_json::to_vec(&(&self.channels,rows)).map_err(|_|Error::Internal)?;
        Ok(Sha256::digest(bytes).into())
    }
}

#[cfg(not(feature="search-text"))]
fn ranked(_: &Service<Policy>, _: &Viewer<'_,Policy>, _: &Package, _: &Query,
    _: &Entry, _: &str) -> Result<Ranked, Error> { Err(Error::IndexNotReady) }

#[cfg(feature="search-text")]
fn ranked(service:&Service<Policy>, viewer:&Viewer<'_,Policy>, package:&Package, q:&Query,
    entry:&Entry, session:&str) -> Result<Ranked,Error> {
    let provider=service.search.as_ref().ok_or(Error::IndexNotReady)?;
    let index=provider.desktop_index(&q.workspace,&q.release).ok_or(Error::IndexNotReady)?;
    let scope=index.corpus.scope();
    if scope.workspace!=q.workspace || scope.release!=q.release || scope.manifest!=entry.digest
        || scope.rules!=viewer.rules {return Err(Error::BadSource)}
    let mut ranked=Ranked::empty();
    // The shared search API ranks entities. It cannot attribute a score to
    // one of several independent spans. Omit such ambiguous projections.
    let mut unique=BTreeMap::new();
    for chunk in index.corpus.chunks() {
        unique.entry(chunk.span.entity.to_string()).and_modify(|v|*v=None).or_insert(Some(chunk));
    }
    let authorization=format!("{:x}",Sha256::digest(serde_json::to_vec(&(
        session,&entry.digest,&entry.repository,&entry.origins,&q.repository,&q.origin
    )).map_err(|_|Error::Internal)?));
    for channel in ["text","vector"] {
        let descriptor=match channel {
            "text"=>index.text.map(|c| json!({"workspace":q.workspace,"release":q.release,
                "generation":c.generation,"tokenizer":c.tokenizer,"chunker":c.chunker})),
            _=>index.vector.map(|c| json!({"workspace":q.workspace,"release":q.release,
                "generation":c.generation,"tokenizer":c.tokenizer,"chunker":c.chunker,
                "model":c.model,"dimensions":c.dimensions,"distance":c.distance})),
        };
        let Some(descriptor)=descriptor else{continue};
        let request=Request{id:"desktop-search".into(),op:"search".into(),
            args:json!({"workspace":q.workspace,"release":q.release,"text":q.text,"mode":channel,"limit":100})};
        (viewer.authorize)()?;
        let result=match provider.search(package,&viewer.scope,&request,&authorization){
            Err(Error::IndexNotReady)=>continue,
            other=>other?,
        };
        (viewer.authorize)()?;
        if result["workspace"]!=q.workspace || result["release"]!=q.release {return Err(Error::BadSource)}
        let generation=descriptor["generation"].as_str().ok_or(Error::BadSource)?;
        for hit in result["items"].as_array().ok_or(Error::BadSource)? {
            let entity=hit["entity"].as_str().ok_or(Error::BadSource)?;
            let Some(Some(chunk))=unique.get(entity) else{continue};
            let score=hit["score"].as_f64().filter(|v|v.is_finite()&&*v>0.0).ok_or(Error::BadSource)?;
            if hit["source"]!=channel {return Err(Error::BadSource)}
            let key=(chunk.span.entity.clone(),chunk.span.object.clone(),chunk.lo,chunk.hi);
            ranked.by_span.entry(key).or_insert_with(||Rank{
                channel:channel.into(),generation:generation.into(),score});
        }
        ranked.channels[channel]=descriptor;
    }
    if ranked.channels["text"].is_null() && ranked.channels["vector"].is_null(){
        return Err(Error::IndexNotReady)
    }
    Ok(ranked)
}

pub(super) struct Window {
    repository: String,
    session: Option<String>,
    pin: Option<Pin>,
    positions: BTreeMap<String, Position>,
}

impl Window {
    pub(super) fn bind(service: &Service<Policy>, repository: &str) -> Self {
        Self { repository: repository.to_owned(), session:random_token().ok(), pin: read(service).ok().map(|p| p.0),
            positions: BTreeMap::new() }
    }

    fn check(&mut self, service: &Service<Policy>) -> Result<Config, Error> {
        if let Some(pin) = self.pin {
            if let Ok((current, config)) = read(service) {
                if current == pin { return Ok(config); }
            }
        }
        self.positions.clear();
        self.pin = None;
        Err(Error::Forbidden)
    }

    pub(super) fn page(&mut self, service: &Service<Policy>, viewer: &Viewer<'_, Policy>,
        req: &Request, now: Instant) -> Result<Value, Error>
    {
        let mut query = parse(req, viewer.workspace)?;
        let config = self.check(service)?;
        let entry = config.entries.iter().find(|e| e.repository == self.repository
            && e.release == query.release).ok_or(Error::Forbidden)?;
        self.positions.retain(|_, state| state.expires > now);
        let previous = query.cursor.take();
        let (offset, expires, prior) = if let Some(token) = &previous {
            let old = self.positions.remove(token).ok_or(Error::BadCursor)?;
            if old.query != query { return Err(Error::BadCursor); }
            (old.offset, old.expires, Some(old.index))
        } else {
            (0, now + TTL, None)
        };
        (viewer.authorize)()?;
        let lease = viewer.catalog.pin(viewer.grant, &entry.release, viewer.rules, expires).map_err(failure)?;
        let package = viewer.catalog.read(viewer.grant, &lease).map_err(failure)?;
        if package.release != query.release || package.schema != viewer.rules || !service.policy.allows(&package) {
            return Err(Error::Forbidden);
        }
        inventory(&package,&query,entry)?;
        let ranked=if query.mode=="hybrid" {
            match ranked(service,viewer,&package,&query,entry,self.session.as_deref().ok_or(Error::Internal)?) {
                Err(Error::IndexNotReady) if prior.is_some()=>return Err(Error::BadCursor),
                other=>other?,
            }
        }else{Ranked::empty()};
        let index=ranked.fingerprint()?;
        if prior.is_some_and(|previous|previous!=index){return Err(Error::BadCursor)}
        let (items, more, covered) = scan(&package, entry, &query, offset, viewer.authorize,&ranked)?;
        lease.revision(viewer.grant).map_err(failure)?;
        self.check(service)?;
        (viewer.authorize)()?;
        if Instant::now() >= expires { return Err(Error::BadCursor); }
        let next = if let Some(offset) = more {
            let token = random_token()?;
            if self.positions.contains_key(&token) || previous.as_ref() == Some(&token) { return Err(Error::Internal); }
            if self.positions.len() >= MAX_CURSORS {
                let oldest = self.positions.iter().min_by_key(|(_, p)| p.expires)
                    .map(|(k, _)| k.clone()).ok_or(Error::Internal)?;
                self.positions.remove(&oldest);
            }
            self.positions.insert(token.clone(), Position { query, offset, expires, index });
            Some(token)
        } else { None };
        let coverage=if covered{"partial"}else{"unknown"};
        Ok(json!({"workspace":viewer.workspace,"release":entry.release,"channels":ranked.channels,
            "coverage":coverage,"next_cursor":next,"items":items}))
    }
}

// A grant binds a package digest to one repository. If a native inventory
// is present it must agree, including the absence of dependency mounts.
fn inventory(package: &Package, query: &Query, entry: &Entry) -> Result<(), Error> {
    #[derive(Deserialize)]
    struct Header { publication: Publication }
    for ((table,_), id, _, _, _) in &package.sources {
        if table != "validTarget" { continue; }
        let at = package.objects.binary_search_by(|(key,_)| key.cmp(id)).map_err(|_| Error::BadSource)?;
        let bytes = &package.objects[at].1;
        let header: Header = serde_json::from_slice(bytes).map_err(|_| Error::Forbidden)?;
        let snap = Snapshot::restore(bytes, &header.publication).map_err(|_| Error::Forbidden)?;
        if header.publication.release != entry.release || snap.inputs().workspace != query.workspace
            || snap.inputs().root.repository != entry.repository || !snap.inputs().dependencies.is_empty()
        { return Err(Error::Forbidden); }
    }
    Ok(())
}

fn coordinate<'a>(table: &str, args: &'a [Nat]) -> Option<(&'static str, &'a Nat)> {
    match (table, args) {
        ("rangeAt", [occ, _, _, _]) => Some(("code", occ)),
        ("rangeAtDoc", [frag, _]) | ("docRange", [frag, _, _]) => Some(("document", frag)),
        ("eventRow", [_, event, _, _, _]) | ("observation", [event, _, _, _, _]) => Some(("runtime", event)),
        _ => None,
    }
}

// Bound the preview around the literal. Offsets stay relative to the
// archived object, even when the source is a long paragraph or trace entry.
fn window<'a>(raw: &'a [u8], needle: &str) -> Option<(usize, &'a str)> {
    let text = std::str::from_utf8(raw).ok()?;
    let hit = text.find(needle)?;
    let mut start = hit.saturating_sub(1536).min(text.len().saturating_sub(4096));
    while !text.is_char_boundary(start) { start += 1; }
    let mut end = text.len().min(start + 4096);
    while !text.is_char_boundary(end) { end -= 1; }
    let part = &text[start..end];
    excerpt(part).then_some((start, part))
}

fn scan(package: &Package, entry: &Entry, q: &Query, start: usize, check: &dyn Fn()->Result<(),Error>, ranked:&Ranked)
    -> Result<(Vec<Hit>, Option<usize>, bool), Error>
{
    let mut items = Vec::new();
    let mut remaining = 128 * 1024 * 1024usize;
    let mut covered=false;
    if q.repository.as_ref().is_some_and(|r| r != &entry.repository) { return Ok((items,None,false)); }
    for (i, ((table,args), object, lo, hi, producer)) in package.sources.iter().enumerate().skip(start) {
        if i % 512 == 0 { check()?; }
        let Some((family, entity)) = coordinate(table, args) else { continue };
        if !entry.origins.contains(family) || q.origin.as_deref().is_some_and(|s| s != family) { continue; }
        let (Ok(a),Ok(b)) = (usize::try_from(&lo.0), usize::try_from(&hi.0)) else { continue };
        if a >= b { continue; }
        let at = package.objects.binary_search_by(|(key,_)| key.cmp(object)).map_err(|_| Error::BadSource)?;
        let raw = package.objects[at].1.get(a..b).ok_or(Error::BadSource)?;
        remaining = remaining.checked_sub(raw.len()).ok_or(Error::Timeout)?;
        if !covered {covered=std::str::from_utf8(raw).is_ok_and(|text| !text.trim().is_empty()
            && !text.contains('\u{fffd}') && !text.chars().any(|c| c.is_control()&&!matches!(c,'\n'|'\r'|'\t')));}
        let rank=if ranked.by_span.is_empty(){None}else{ranked.by_span.get(&(entity.clone(),object.clone(),a,b))};
        let (shift,text,channel,score,generation,reason)=if let Some((shift,text))=window(raw,&q.text){
            (shift,text,"exact",1.0,None,"原文匹配")
        }else if let Some(rank)=rank {
            let Some(text)=std::str::from_utf8(raw).ok().filter(|s|excerpt(s)) else{continue};
            let reason=if rank.channel=="text"{"分词匹配"}else{"向量近邻"};
            (0,text,rank.channel.as_str(),rank.score,Some(rank.generation.clone()),reason)
        }else{continue};
        let a = a + shift;
        let b = a + text.len();
        covered=true;
        if items.len() == PAGE_SIZE { return Ok((items, Some(i), true)); }
        let key = serde_json::to_vec(&("desktop-search/1", &entry.digest, i, object, a, b, producer))
            .map_err(|_| Error::Internal)?;
        let fragment = format!("{:x}", Sha256::digest(key));
        let entity = entity.to_string();
        let label = format!("{table} · {entity}");
        if !name(&label) { continue; }
        items.push(Hit { workspace:q.workspace.clone(), release:q.release.clone(),
            repository:entry.repository.clone(), origin:family.into(), entity, fragment, label,
            excerpt:text.to_owned(), reason:format!("{reason} · 字节 {a}–{b}"), score, channel:channel.into(),generation });
    }
    Ok((items, None, covered))
}
