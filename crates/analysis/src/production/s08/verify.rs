//! Directional evidence for one concrete message only. The encoder's
//! original values, decoder results and any lossy equivalence come from a
//! second pinned record. Never infer a type from width or a null from zero.
use super::{Error, Id, Label, Result, link::{Checked, Codec, Gap, Key}, trace::{Location, Side}};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap,BTreeSet},ops::Range};

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub enum Endian { Little, Big }

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Integer {
    pub width:u8,
    pub signed:bool,
    pub endian:Endian,
}

#[derive(Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Encoding {
    /// Resolve only from the actual field declaration at this endpoint.
    Protobuf,
    Integer(Integer),
    Enum { repr:Integer, variants:Vec<(i128,String)> },
    Bytes,
    Utf8,
}

#[derive(Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub encoding:Encoding,
    pub min:usize,
    pub max:usize,
    /// Explicit nullable representation for sequential fields only.
    pub null:Option<Vec<u8>>,
}

#[derive(Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Value {
    Null, Integer(i128), Boolean(bool), Symbol(String), Bytes(Vec<u8>), Text(String),
    /// Keep NaNs, signed zero and infinities bit-exact.
    Float32(u32), Float64(u64),
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub enum Equality { Exact, AsciiCaseInsensitive }

#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// Full field start, not the payload start. Repetitions stay distinct.
    pub offset:usize,
    pub rule:Id,
    pub write:Domain,
    pub read:Domain,
    pub original:Value,
    pub decoded:Value,
    pub equality:Equality,
}

#[derive(Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub exchange:Id,
    pub values:Vec<Observation>,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum Reason {
    MissingRequired(u32),
    Unknown(u32),
    Rejected,
    NoConsumer(Gap),
    MissingObservation,
    Length,
    Width,
    Range,
    Representation,
    InvalidText,
    Enum,
    Null,
    Encoder,
    Decoder,
    NotEquivalent,
    Unsupported,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Finding {
    pub side:Side,
    pub bytes:Range<usize>,
    pub reason:Reason,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Replay {
    pub exchange:Id,
    pub sample:Id,
    pub writer_version:Id,
    pub reader_version:Id,
    pub passed:BTreeMap<usize,Equality>,
    pub findings:Vec<Finding>,
}

type Decode<T>=std::result::Result<T,Reason>;

fn integer(raw:&[u8],spec:&Integer)->Decode<i128> {
    if !matches!(spec.width,1|2|4|8) || raw.len()!=usize::from(spec.width) { return Err(Reason::Width); }
    let mut bits=0i128;
    for (i,&b) in raw.iter().enumerate() {
        let place=if spec.endian==Endian::Little { i } else { raw.len()-1-i };
        bits|=i128::from(b)<<(8*place);
    }
    let modulus=1i128<<(8*raw.len());
    if spec.signed && bits>=modulus/2 { bits-=modulus; }
    Ok(bits)
}

fn varint(raw:&[u8])->Decode<u64> {
    if !(1..=10).contains(&raw.len()) { return Err(Reason::Width); }
    let mut bits=0u64;
    for (i,&b) in raw.iter().enumerate() {
        if (i==9 && b>1) || ((b&128)==0)!=(i+1==raw.len()) { return Err(Reason::Representation); }
        bits|=u64::from(b&127)<<(i*7);
    }
    Ok(bits)
}

fn text(raw:&[u8])->Decode<Value> {
    std::str::from_utf8(raw).map(|s|Value::Text(s.into())).map_err(|_|Reason::InvalidText)
}

fn protobuf(raw:&[u8],ty:&str)->Decode<Value> {
    let fixed=|width,signed|integer(raw,&Integer{width,signed,endian:Endian::Little});
    let value=match ty {
        "string"=>return text(raw),
        "bytes"=>return Ok(Value::Bytes(raw.to_vec())),
        "float"=>return Ok(Value::Float32(fixed(4,false)? as u32)),
        "double"=>return Ok(Value::Float64(fixed(8,false)? as u64)),
        "fixed32"=>fixed(4,false)?,
        "fixed64"=>fixed(8,false)?,
        "sfixed32"=>fixed(4,true)?,
        "sfixed64"=>fixed(8,true)?,
        "bool"=>return match varint(raw)? {
            n @ 0..=1=>Ok(Value::Boolean(n!=0)),
            _=>Err(Reason::Range),
        },
        "int32"|"int64"|"sint32"|"sint64"|"uint32"|"uint64"=>{
            let n=varint(raw)?;
            let value=if ty.starts_with('u') { i128::from(n) }
                else if ty.starts_with('s') { i128::from(n>>1)^(-i128::from(n&1)) }
                else { i128::from(n as i64) };
            if (ty=="uint32" && u32::try_from(value).is_err())
                || (matches!(ty,"int32"|"sint32") && i32::try_from(value).is_err()) {
                return Err(Reason::Range);
            }
            value
        }
        _=>return Err(Reason::Unsupported),
    };
    Ok(Value::Integer(value))
}

fn value(raw:&[u8],codec:Codec<'_>,key:&Key,domain:&Domain,wire:Option<u8>)->Decode<Value> {
    if domain.min>domain.max || !(domain.min..=domain.max).contains(&raw.len()) {
        return Err(Reason::Length);
    }
    match (codec,key) {
        (Codec::Tagged{inventory,scope},Key::Tag{number,..})=>{
            if domain.null.is_some() || domain.encoding!=Encoding::Protobuf { return Err(Reason::Representation); }
            let field=&inventory.messages[scope].fields[number];
            if field.label==Label::Repeated && wire==Some(2) && !matches!(field.ty.as_str(),"string"|"bytes") {
                // Packed arrays require element-level values. Do not treat
                // a one-element packed sample as a scalar observation.
                return Err(Reason::Unsupported);
            }
            protobuf(raw,&field.ty)
        }
        (Codec::Ordered{..},Key::Site(_))=>{
            if domain.null.as_deref()==Some(raw) { return Ok(Value::Null); }
            match &domain.encoding {
                Encoding::Integer(repr)=>integer(raw,repr).map(Value::Integer),
                Encoding::Bytes=>Ok(Value::Bytes(raw.to_vec())),
                Encoding::Utf8=>text(raw),
                Encoding::Protobuf=>Err(Reason::Representation),
                Encoding::Enum{repr,variants}=>{
                    let n=integer(raw,repr)?;
                    let mut codes=BTreeSet::new();
                    let mut names=BTreeSet::new();
                    let mut found=None;
                    let bits=repr.width*8;
                    let upper=1i128<<(bits-u8::from(repr.signed));
                    let lower=if repr.signed {-upper} else {0};
                    for (code,name) in variants {
                        if !codes.insert(code) || !names.insert(name) || name.trim().is_empty()
                            || !(lower..upper).contains(code) { return Err(Reason::Enum); }
                        if n==*code { found=Some(Value::Symbol(name.clone())); }
                    }
                    found.ok_or(Reason::Enum)
                }
            }
        }
        _=>Err(Reason::Representation),
    }
}

fn equivalent(a:&Value,b:&Value,eq:Equality)->bool {
    match (eq,a,b) {
        (Equality::Exact,_,_)=>a==b,
        (Equality::AsciiCaseInsensitive,Value::Text(x),Value::Text(y))=>
            x.is_ascii() && y.is_ascii() && x.eq_ignore_ascii_case(y),
        _=>false,
    }
}

fn check_values(link:&Checked<'_>,t:&super::link::Transfer,proof:&Observation,
    wire:Option<u8>)->std::result::Result<(),(Side,Reason)> {
    let [a,b]=link.codecs();
    let bytes=link.raw().get(t.value.clone()).ok_or((Side::Encode,Reason::Range))?;
    let sent=value(bytes,a,&t.source,&proof.write,wire).map_err(|r|(Side::Encode,r))?;
    let received=value(bytes,b,&t.target,&proof.read,wire).map_err(|r|(Side::Decode,r))?;
    if !equivalent(&proof.original,&sent,proof.equality) {
        return Err((Side::Encode,if sent==Value::Null || proof.original==Value::Null {Reason::Null} else {Reason::Encoder}));
    }
    if received!=proof.decoded {
        return Err((Side::Decode,if received==Value::Null || proof.decoded==Value::Null {Reason::Null} else {Reason::Decoder}));
    }
    if !equivalent(&proof.original,&proof.decoded,proof.equality) {
        return Err((Side::Decode,Reason::NotEquivalent));
    }
    Ok(())
}

/// The sample digest must be authorized independently of the codec logs.
/// Results are indexed by the actually traversed field occurrences only.
pub fn check(link:&Checked<'_>,raw:&[u8],approved:Id)->Result<Replay> {
    if raw.len()>16*1024*1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(raw))!=approved { return Err(Error::Digest); }
    let sample:Sample=serde_json::from_slice(raw).map_err(|_|Error::Invalid)?;
    if sample.exchange!=link.evidence() { return Err(Error::Digest); }
    let mut observations=BTreeMap::new();
    for proof in sample.values {
        if observations.insert(proof.offset,proof).is_some() { return Err(Error::Collision); }
    }
    let mut result=Replay {
        exchange:sample.exchange,sample:approved,writer_version:link.writer().frame.version,
        reader_version:link.reader().frame.version,passed:BTreeMap::new(),findings:vec![],
    };
    let mut wires=BTreeMap::new();
    for (codec,trace) in link.codecs().into_iter().zip([link.writer(),link.reader()]) {
        let side=trace.frame.side;
        if let Some(rest)=&trace.rejected {
            result.findings.push(Finding{side,bytes:rest.clone(),reason:Reason::Rejected});
        }
        let Codec::Tagged{inventory,scope}=codec else { continue };
        let mut seen=BTreeSet::new();
        for step in &trace.steps {
            let Location::Tagged{number,wire,declaration,..}=step.field else { return Err(Error::Invalid) };
            if side==Side::Encode { wires.insert(step.event.bytes.start,wire); }
            if declaration.is_none() {
                result.findings.push(Finding{side,bytes:step.event.bytes.clone(),reason:Reason::Unknown(number)});
            }
            seen.insert(number);
        }
        if trace.rejected.is_none() {
            for (&number,field) in &inventory.messages[scope].fields {
                if field.label==Label::Required && !seen.contains(&number) {
                    let end=link.raw().len();
                    result.findings.push(Finding{side,bytes:end..end,reason:Reason::MissingRequired(number)});
                }
            }
        }
    }
    for (span,gap) in link.pending() {
        result.findings.push(Finding{side:Side::Decode,bytes:span.clone(),reason:Reason::NoConsumer(*gap)});
    }
    for t in link.transfers() {
        let Some(proof)=observations.remove(&t.bytes.start) else {
            result.findings.push(Finding{side:Side::Encode,bytes:t.bytes.clone(),reason:Reason::MissingObservation});
            continue;
        };
        if proof.rule!=t.rule { return Err(Error::Invalid); }
        match check_values(link,t,&proof,wires.get(&t.bytes.start).copied()) {
            Ok(())=>{ result.passed.insert(t.bytes.start,proof.equality); }
            Err((side,reason))=>result.findings.push(Finding{side,bytes:t.value.clone(),reason}),
        }
    }
    if !observations.is_empty() { return Err(Error::Invalid); }
    Ok(result)
}
