//! One direction of one authenticated exchange. Matching a tag or a byte
//! offset is insufficient. Require an explicit versioned field rule and an
//! observed reader with a downstream use. No R30/R35 facts are synthesized.
use super::{Error, Id, Inventory, Result, trace::{self, Access, Frame, Location, Op, Side, Trace}};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};

#[derive(Clone, Copy, Debug)]
pub enum Codec<'a> {
    Tagged { inventory:&'a Inventory, scope:&'a str },
    Ordered { plan:&'a [Op] },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Key {
    Tag { scope:String, number:u32, name:String },
    Site(Id),
}

impl Key {
    pub fn from_location(location:Location<'_>)->Option<Self> {
        match location {
            Location::Sequential {site}=>Some(Self::Site(site)),
            Location::Tagged {scope,number,declaration:Some(name),..}=>
                Some(Self::Tag {scope:scope.into(),number,name:name.into()}),
            _=>None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Digest of the separately approved correspondence or rename.
    pub id:Id,
    pub source:Key,
    pub target:Key,
    pub conditions:BTreeMap<String,String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub protocol:Id,
    pub run:Id,
    pub transaction:Id,
    pub sender:Id,
    pub receiver:Id,
    pub encode:Frame,
    pub decode:Frame,
    pub writer_log:Id,
    pub reader_log:Id,
    pub rules:Vec<Rule>,
    /// Authenticated observations, not values supplied by a query.
    pub conditions:BTreeMap<String,String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub source:Key,
    pub target:Key,
    pub origin:Id,
    pub writer:Id,
    pub reader:Id,
    pub consumer:Id,
    pub bytes:Range<usize>,
    pub value:Range<usize>,
    pub rule:Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap { Rejected, Unknown, Unused, Unmapped, Condition, Layout, Declaration }

pub struct Checked<'a> {
    evidence:Id,
    raw:Vec<u8>,
    exchange:Exchange,
    codecs:[Codec<'a>;2],
    writer:Trace<'a>,
    reader:Trace<'a>,
    transfers:Vec<Transfer>,
    pending:Vec<(Range<usize>,Gap)>,
}

impl<'a> Checked<'a> {
    pub fn protocol(&self)->Id { self.exchange.protocol }
    pub fn sender(&self)->Id { self.exchange.sender }
    pub fn receiver(&self)->Id { self.exchange.receiver }
    pub fn evidence(&self)->Id { self.evidence }
    pub fn raw(&self)->&[u8] { &self.raw }
    pub fn writer(&self)->&Trace<'a> { &self.writer }
    pub fn reader(&self)->&Trace<'a> { &self.reader }
    pub fn transfers(&self)->&[Transfer] { &self.transfers }
    pub fn pending(&self)->&[(Range<usize>,Gap)] { &self.pending }
    pub fn codecs(&self)->[Codec<'a>;2] { self.codecs }
    pub fn exchange(&self)->&Exchange { &self.exchange }
    pub fn conditions(&self)->&BTreeMap<String,String> { &self.exchange.conditions }
}

fn replay<'a>(frame:&Frame,raw:&[u8],codec:Codec<'a>,log:&[u8],pin:Id)->Result<Trace<'a>> {
    let capture=trace::Capture::open(log,pin)?;
    match codec {
        Codec::Tagged {inventory,scope}=>trace::tagged(frame.clone(),raw,inventory,scope,&capture),
        Codec::Ordered {plan}=>trace::ordered(frame.clone(),raw,plan,&capture),
    }
}

fn corresponds(key:&Key,layout:Codec<'_>)->bool {
    match (key,layout) {
        (Key::Site(_),Codec::Ordered{..})=>true,
        (Key::Tag {scope,number,name},Codec::Tagged{inventory,scope:selected})=>
            scope==selected && inventory.messages.get(scope).and_then(|m|m.fields.get(number))
                .is_some_and(|field|field.name==*name),
        _=>false,
    }
}

fn same_representation(codecs:[Codec<'_>;2],source:&Key,target:&Key)->bool {
    match (codecs,source,target) {
        ([Codec::Tagged{inventory:a,scope:x},Codec::Tagged{inventory:b,scope:y}],
            Key::Tag{number:i,..},Key::Tag{number:j,..})=>{
            let l=&a.messages[x].fields[i];
            let r=&b.messages[y].fields[j];
            // Non-scalar messages need an independent nested replay.
            i==j && l.ty==r.ty && l.label==r.label && l.default==r.default
                && a.messages[x].syntax==b.messages[y].syntax
                && matches!(l.ty.as_str(),"int32"|"int64"|"sint32"|"sint64"|"uint32"|"uint64"
                    |"fixed32"|"sfixed32"|"fixed64"|"sfixed64"|"bool"|"double"|"float"|"bytes"|"string")
        }
        ([Codec::Ordered{..},Codec::Ordered{..}],Key::Site(_),Key::Site(_))=>true,
        _=>false,
    }
}

/// The trusted host binds the exchange digest to both protocol versions,
/// endpoints, run, approved rule IDs, active conditions and log identities.
/// A reversed direction requires its own exchange and independent replay.
pub fn check<'a>(bytes:&[u8],approved:Id,raw:&[u8],codecs:[Codec<'a>;2],
    writer_log:&[u8],reader_log:&[u8])->Result<Checked<'a>> {
    if bytes.len()>4*1024*1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(bytes))!=approved { return Err(Error::Digest); }
    let exchange:Exchange=serde_json::from_slice(bytes).map_err(|_|Error::Invalid)?;
    // Canonical records also reject duplicate condition keys.
    if serde_json::to_vec(&exchange).map_err(|_|Error::Invalid)?!=bytes
        || exchange.encode.side!=Side::Encode || exchange.decode.side!=Side::Decode
        || exchange.encode.invocation==exchange.decode.invocation
        || exchange.encode.object!=exchange.decode.object
    { return Err(Error::Invalid); }
    let writer=replay(&exchange.encode,raw,codecs[0],writer_log,exchange.writer_log)?;
    let reader=replay(&exchange.decode,raw,codecs[1],reader_log,exchange.reader_log)?;
    let mut pending=Vec::new();
    let mut transfers=Vec::new();
    let mut ids=BTreeSet::new();
    let mut active=BTreeMap::new();
    let mut targets=BTreeSet::new();
    let mut mentioned=BTreeSet::new();
    let mut uncertain=BTreeSet::new();
    let mut uncertain_targets=BTreeSet::new();
    for rule in &exchange.rules {
        if !ids.insert(rule.id) { return Err(Error::Collision); }
        if !corresponds(&rule.source,codecs[0]) || !corresponds(&rule.target,codecs[1]) {
            return Err(Error::Invalid);
        }
        mentioned.insert(&rule.source);
        if rule.conditions.keys().any(|k|k.trim().is_empty()) { return Err(Error::Invalid); }
        if rule.conditions.iter().any(|(k,v)|exchange.conditions.get(k).is_some_and(|actual|actual!=v)) {
            continue;
        }
        if rule.conditions.keys().any(|k|!exchange.conditions.contains_key(k)) {
            uncertain.insert(&rule.source);
            uncertain_targets.insert(&rule.target);
            continue;
        }
        if active.insert(&rule.source,rule).is_some() || !targets.insert(&rule.target) {
            return Err(Error::Collision);
        }
    }
    let mut reads=BTreeMap::new();
    for step in &reader.steps {
        if reads.insert(step.event.bytes.start,step).is_some() { return Err(Error::Collision); }
    }
    for write in &writer.steps {
        let span=write.event.bytes.clone();
        if reader.rejected.is_some() { pending.push((span,Gap::Rejected)); continue; }
        let Some(read)=reads.get(&span.start) else { pending.push((span,Gap::Layout)); continue };
        if span!=read.event.bytes || write.event.value!=read.event.value ||
            write.lead!=read.lead || write.length!=read.length {
            pending.push((span,Gap::Layout)); continue;
        }
        let Some(source)=Key::from_location(write.field) else { return Err(Error::Invalid) };
        let Some(target)=Key::from_location(read.field) else { pending.push((span,Gap::Unknown)); continue };
        if uncertain.contains(&source) || uncertain_targets.contains(&target) {
            pending.push((span,Gap::Condition)); continue;
        }
        let Some(rule)=active.get(&source) else {
            pending.push((span,if mentioned.contains(&source) {Gap::Condition} else {Gap::Unmapped}));
            continue;
        };
        if rule.target!=target || !same_representation(codecs,&source,&target) {
            pending.push((span,Gap::Declaration)); continue;
        }
        let (Access::Write{origin},Access::Read{consumer:Some(consumer)})=
            (write.event.access,read.event.access) else { pending.push((span,Gap::Unused)); continue };
        transfers.push(Transfer {source,target,origin,writer:write.event.site,reader:read.event.site,
            consumer,bytes:span,value:read.event.value.clone(),rule:rule.id});
    }
    Ok(Checked {evidence:approved,raw:raw.to_vec(),exchange,codecs,writer,reader,transfers,pending})
}
