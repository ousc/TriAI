//! S08 declaration inventory. Parses a strict protobuf subset and protoc's
//! binary FileDescriptorSet. No imports are opened, no implicit ordinals are
//! assigned. Only explicit tags are eligible for later R30 projection.
use super::observation::Id;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

pub mod trace;
pub mod link;
pub mod agent;
pub mod incremental;
pub mod verify;
pub mod pipeline;

const END: u32 = 1 << 29;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error { Invalid, Unsupported, Limit, Digest, Collision }
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Format { Proto, DescriptorSet }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax { Proto2, Proto3 }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label { Required, Optional, Repeated, Singular }

#[derive(Debug)]
pub struct Field {
    pub name: String,
    /// Declared spelling. A relative type name is not a resolved reference.
    pub ty: String,
    pub label: Label,
    /// Raw literal for .proto, descriptor default_value for generated input.
    /// Omission does not assert a language-specific default.
    pub default: Option<String>,
    pub span: Range<usize>,
}

#[derive(Debug)]
pub struct Message {
    pub syntax: Syntax,
    pub span: Range<usize>,
    pub fields: BTreeMap<u32, Field>,
    /// Half-open ranges, never expanded into a list of slots.
    pub reserved: Vec<Range<u32>>,
    pub reserved_names: BTreeSet<String>,
}

#[derive(Debug)]
pub struct Inventory {
    /// Frozen protocol revision supplied by the host, distinct from syntax.
    pub version: Id,
    pub object: Id,
    pub format: Format,
    /// Fully qualified package and enclosing message path, including leaf.
    pub messages: BTreeMap<String, Message>,
}

fn ident(s: &str) -> bool {
    s.len() <= 255 && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn qualified(s: &str) -> bool {
    s.len() <= 1024 && s.split('.').all(ident)
}

fn scope(parent: &str, name: &str) -> Result<String> {
    if !ident(name) { return Err(Error::Invalid); }
    let key = if parent.is_empty() { name.to_owned() } else { format!("{parent}.{name}") };
    if key.len() > 1024 { return Err(Error::Limit); }
    Ok(key)
}

impl Message {
    fn new(syntax: Syntax, span: Range<usize>) -> Self {
        Self { syntax, span, fields: BTreeMap::new(), reserved: vec![], reserved_names: BTreeSet::new() }
    }

    fn field(&mut self, tag: u32, field: Field) -> Result<()> {
        if !(1..END).contains(&tag) || (19000..=19999).contains(&tag)
            || !ident(&field.name) || !qualified(field.ty.strip_prefix('.').unwrap_or(&field.ty))
            || (self.syntax == Syntax::Proto3 && (field.label == Label::Required || field.default.is_some()))
            || (field.label == Label::Repeated && field.default.is_some())
        { return Err(Error::Invalid); }
        if self.fields.insert(tag, field).is_some() { return Err(Error::Collision); }
        Ok(())
    }

    fn finish(mut self, name: String, out: &mut Inventory) -> Result<()> {
        self.reserved.sort_unstable_by_key(|r| r.start);
        let mut end = 1;
        for r in &self.reserved {
            if r.start < end || r.is_empty() || r.end > END { return Err(Error::Invalid); }
            if self.fields.range(r.clone()).next().is_some() { return Err(Error::Collision); }
            end = r.end;
        }
        let mut names = BTreeSet::new();
        for f in self.fields.values() {
            if self.reserved_names.contains(&f.name) || !names.insert(&f.name) {
                return Err(Error::Collision);
            }
        }
        if out.messages.insert(name, self).is_some() { return Err(Error::Collision); }
        Ok(())
    }
}

/// Byte ranges always refer to the original object, including nested records.
pub fn extract(version: Id, object: Id, format: Format, raw: &[u8]) -> Result<Inventory> {
    if raw.len() > 8 * 1024 * 1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(raw)) != object { return Err(Error::Digest); }
    let mut out = Inventory { version, object, format, messages: BTreeMap::new() };
    match format {
        Format::Proto => Text::new(std::str::from_utf8(raw).map_err(|_| Error::Invalid)?)?.file(&mut out)?,
        Format::DescriptorSet => descriptors(raw, &mut out)?,
    }
    Ok(out)
}

struct Text<'a> {
    raw: &'a str,
    tokens: Vec<Range<usize>>,
    at: usize,
}

impl<'a> Text<'a> {
    fn new(raw: &'a str) -> Result<Self> {
        let mut tokens = Vec::new();
        let bytes = raw.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            let b = bytes[i];
            i += 1;
            match b {
                b if b.is_ascii_whitespace() => continue,
                b'/' if bytes.get(i) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
                    continue;
                }
                b'/' if bytes.get(i) == Some(&b'*') => {
                    i += 1;
                    i += raw[i..].find("*/").ok_or(Error::Invalid)? + 2;
                    continue;
                }
                b'"' | b'\'' => loop {
                    let c = *bytes.get(i).ok_or(Error::Invalid)?;
                    i += 1;
                    if c == b { break; }
                    if matches!(c, b'\r' | b'\n' | 0) { return Err(Error::Invalid); }
                    if c == b'\\' { i += 1; }
                },
                b if b.is_ascii_alphanumeric() || b == b'_' => {
                    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
                }
                b'{' | b'}' | b'[' | b']' | b'=' | b',' | b';' | b'.' | b'-' | b'+' => {}
                _ => return Err(Error::Unsupported),
            }
            if tokens.len() >= 262144 { return Err(Error::Limit); }
            tokens.push(start..i);
        }
        Ok(Self { raw, tokens, at: 0 })
    }

    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.at).map(|r| &self.raw[r.clone()])
    }
    fn take(&mut self) -> Result<&'a str> {
        let s = self.peek().ok_or(Error::Invalid)?;
        self.at += 1;
        Ok(s)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() != Some(s) { return false; }
        self.at += 1;
        true
    }
    fn need(&mut self, s: &str) -> Result<()> {
        if self.eat(s) { Ok(()) } else { Err(Error::Invalid) }
    }
    fn number(&mut self) -> Result<u32> {
        let s = self.take()?;
        if s.starts_with('0') { return Err(Error::Unsupported); }
        s.parse().map_err(|_| Error::Invalid)
    }
    fn path(&mut self) -> Result<String> {
        let mut s = self.take()?.to_owned();
        while self.eat(".") {
            s.push('.');
            s.push_str(self.take()?);
        }
        if !qualified(&s) { return Err(Error::Invalid); }
        Ok(s)
    }
    fn file(&mut self, out: &mut Inventory) -> Result<()> {
        self.need("syntax")?;
        self.need("=")?;
        let syntax = match self.take()? {
            "\"proto2\"" | "'proto2'" => Syntax::Proto2,
            "\"proto3\"" | "'proto3'" => Syntax::Proto3,
            _ => return Err(Error::Unsupported),
        };
        self.need(";")?;
        let mut package = String::new();
        if self.eat("package") {
            package = self.path()?;
            self.need(";")?;
        }
        while self.peek().is_some() {
            if self.eat(";") { continue; }
            if self.eat("import") {
                if !self.take()?.starts_with(['"', '\'']) { return Err(Error::Invalid); }
                self.need(";")?;
            } else {
                self.message(&package, syntax, 1, out)?;
            }
        }
        Ok(())
    }
    fn message(&mut self, parent: &str, syntax: Syntax, depth: usize, out: &mut Inventory) -> Result<()> {
        if depth > MAX_DEPTH { return Err(Error::Limit); }
        let start = self.tokens.get(self.at).ok_or(Error::Invalid)?.start;
        self.need("message")?;
        let name = scope(parent, self.take()?)?;
        self.need("{")?;
        let mut message = Message::new(syntax, start..start);
        while !self.eat("}") {
            if self.eat(";") { continue; }
            if self.peek() == Some("message") {
                self.message(&name, syntax, depth + 1, out)?;
            } else if self.eat("reserved") {
                self.reserved(&mut message)?;
            } else {
                self.field(&mut message)?;
            }
        }
        message.span.end = self.tokens[self.at - 1].end;
        message.finish(name, out)
    }
    fn reserved(&mut self, message: &mut Message) -> Result<()> {
        let names = self.peek().is_some_and(|s| s.starts_with(['"', '\'']));
        loop {
            if names {
                let token = self.take()?;
                if !token.starts_with(['"', '\'']) { return Err(Error::Invalid); }
                let name = &token[1..token.len()-1];
                if !ident(name) || !message.reserved_names.insert(name.to_owned()) { return Err(Error::Invalid); }
            } else {
                let start = self.number()?;
                let last = if !self.eat("to") { start } else if self.eat("max") { END-1 } else { self.number()? };
                message.reserved.push(start..last.checked_add(1).ok_or(Error::Invalid)?);
            }
            if !self.eat(",") { break; }
        }
        self.need(";")
    }
    fn field(&mut self, message: &mut Message) -> Result<()> {
        let start = self.tokens.get(self.at).ok_or(Error::Invalid)?.start;
        // In proto3, "option name = 1;" has the shape of an unlabeled
        // field. Never let declaration metadata create a numbered slot.
        if matches!(self.peek(), Some("option" | "enum" | "oneof" | "extensions" | "extend" | "group" | "map")) {
            return Err(Error::Unsupported);
        }
        let label = if self.eat("required") { Label::Required }
            else if self.eat("optional") { Label::Optional }
            else if self.eat("repeated") { Label::Repeated }
            else if message.syntax == Syntax::Proto3 { Label::Singular }
            else { return Err(Error::Invalid); };
        let absolute = self.eat(".");
        let mut ty = self.path()?;
        if absolute { ty.insert(0, '.'); }
        let name = self.take()?.to_owned();
        self.need("=")?;
        let tag = self.number()?;
        let default = if self.eat("[") {
            self.need("default")?;
            self.need("=")?;
            let lo = self.tokens.get(self.at).ok_or(Error::Invalid)?.start;
            let negative = self.eat("-");
            let token = self.take()?;
            if !(ident(token) || token.bytes().all(|c| c.is_ascii_digit())
                || (!negative && token.starts_with(['"', '\'']))) { return Err(Error::Unsupported); }
            let value = self.raw[lo..self.tokens[self.at - 1].end].to_owned();
            self.need("]")?;
            Some(value)
        } else { None };
        self.need(";")?;
        let span = start..self.tokens[self.at - 1].end;
        message.field(tag, Field { name, ty, label, default, span })
    }
}

// Descriptor wire reader. Preserve absolute spans instead of re-encoding
// embedded messages. The accepted descriptor fields use only wire types 0,2.
#[derive(Clone)]
enum Value { Number(u32), Bytes(Range<usize>) }
struct Wire<'a> {
    raw: &'a [u8],
    fields: BTreeMap<u32, Vec<Value>>,
}

fn varint(raw: &[u8], pos: &mut usize) -> Result<u32> {
    let mut n = 0;
    for i in 0..5 {
        let b = *raw.get(*pos).ok_or(Error::Invalid)?;
        *pos += 1;
        if i == 4 && b > 15 { return Err(Error::Invalid); }
        n |= u32::from(b & 127) << (7*i);
        if b < 128 { return Ok(n); }
    }
    Err(Error::Invalid)
}

impl<'a> Wire<'a> {
    fn read(raw: &'a [u8], span: Range<usize>, tags: &[u32], left: &mut usize) -> Result<Self> {
        let mut fields = BTreeMap::<u32, Vec<Value>>::new();
        let mut pos = span.start;
        let data = &raw[..span.end];
        while pos < data.len() {
            *left = left.checked_sub(1).ok_or(Error::Limit)?;
            let key = varint(data, &mut pos)?;
            let tag = key >> 3;
            if !tags.contains(&tag) { return Err(Error::Unsupported); }
            let value = match key & 7 {
                0 => Value::Number(varint(data, &mut pos)?),
                2 => {
                    let size = varint(data, &mut pos)? as usize;
                    if size > data.len() - pos { return Err(Error::Invalid); }
                    let start = pos;
                    pos += size;
                    Value::Bytes(start..pos)
                }
                _ => return Err(Error::Unsupported),
            };
            fields.entry(tag).or_default().push(value);
        }
        Ok(Self { raw, fields })
    }
    fn one(&self, tag: u32) -> Result<Option<&Value>> {
        match self.fields.get(&tag).map(Vec::as_slice) {
            None => Ok(None),
            Some([v]) => Ok(Some(v)),
            _ => Err(Error::Collision),
        }
    }
    fn text(&self, tag: u32) -> Result<Option<&'a str>> {
        match self.one(tag)? {
            Some(Value::Bytes(r)) => Ok(Some(self.string(r.clone())?)),
            None => Ok(None),
            _ => Err(Error::Invalid),
        }
    }
    fn string(&self, span: Range<usize>) -> Result<&'a str> {
        std::str::from_utf8(&self.raw[span]).map_err(|_| Error::Invalid)
    }
    fn number(&self, tag: u32) -> Result<u32> {
        match self.one(tag)? {
            Some(Value::Number(n)) => Ok(*n),
            _ => Err(Error::Invalid),
        }
    }
    fn ranges(&self, tag: u32) -> impl Iterator<Item=Result<Range<usize>>> + '_ {
        self.fields.get(&tag).into_iter().flatten().map(|value| match value {
            Value::Bytes(span) => Ok(span.clone()),
            _ => Err(Error::Invalid),
        })
    }
}

fn descriptors(raw: &[u8], out: &mut Inventory) -> Result<()> {
    let mut left = 262144;
    let set = Wire::read(raw, 0..raw.len(), &[1], &mut left)?;
    let mut files = BTreeSet::new();
    for file in set.ranges(1) {
        // File name, package, dependencies, messages, source info, syntax.
        let f = Wire::read(raw, file?, &[1,2,3,4,9,12], &mut left)?;
        let path = f.text(1)?.ok_or(Error::Invalid)?;
        if path.is_empty() || !files.insert(path) { return Err(Error::Collision); }
        for dep in f.ranges(3) { f.string(dep?)?; }
        if matches!(f.one(9)?, Some(Value::Number(_))) { return Err(Error::Invalid); }
        let package = f.text(2)?.unwrap_or("");
        if !package.is_empty() && !qualified(package) { return Err(Error::Invalid); }
        let syntax = match f.text(12)?.unwrap_or("proto2") {
            "proto2" => Syntax::Proto2,
            "proto3" => Syntax::Proto3,
            _ => return Err(Error::Unsupported),
        };
        for message in f.ranges(4) {
            descriptor(raw, message?, syntax, package, 1, &mut left, out)?;
        }
    }
    if files.is_empty() { return Err(Error::Invalid); }
    Ok(())
}

fn descriptor(raw: &[u8], span: Range<usize>, syntax: Syntax, parent: &str, depth: usize,
    left: &mut usize, out: &mut Inventory) -> Result<()> {
    if depth > MAX_DEPTH { return Err(Error::Limit); }
    let d = Wire::read(raw, span.clone(), &[1,2,3,8,9,10], left)?;
    let name = scope(parent, d.text(1)?.ok_or(Error::Invalid)?)?;
    let mut message = Message::new(syntax, span);
    for range in d.ranges(9) {
        let r = Wire::read(raw, range?, &[1,2], left)?;
        // DescriptorProto.ReservedRange.end is already exclusive.
        message.reserved.push(r.number(1)?..r.number(2)?);
    }
    for r in d.ranges(10) {
        let s = d.string(r?)?;
        if !ident(s) || !message.reserved_names.insert(s.to_owned()) { return Err(Error::Invalid); }
    }
    // A synthetic oneof holds exactly one explicit proto3 optional field.
    // Real alternatives require separate presence conditions.
    let mut groups = BTreeSet::new();
    for r in d.ranges(8) {
        let group = Wire::read(raw, r?, &[1], left)?;
        let id = group.text(1)?.ok_or(Error::Invalid)?;
        if !ident(id) || !groups.insert(id) { return Err(Error::Invalid); }
    }
    let mut used = BTreeSet::new();
    for item in d.ranges(2) {
        let r = item?;
        let f = Wire::read(raw, r.clone(), &[1,3,4,5,6,7,9,10,17], left)?;
        let name = f.text(1)?.ok_or(Error::Invalid)?.to_owned();
        f.text(10)?; // json_name is not the declared field name.
        let tag = f.number(3)?;
        let optional = match f.one(17)? {
            None | Some(Value::Number(0)) => false,
            Some(Value::Number(1)) if syntax == Syntax::Proto3 => true,
            _ => return Err(Error::Invalid),
        };
        if optional {
            let index = f.number(9)? as usize;
            if index >= groups.len() || !used.insert(index) { return Err(Error::Invalid); }
        } else if f.one(9)?.is_some() {
            return Err(Error::Unsupported);
        }
        let label = match f.number(4)? {
            1 if syntax == Syntax::Proto3 && !optional => Label::Singular,
            1 => Label::Optional,
            2 if !optional => Label::Required,
            3 if !optional => Label::Repeated,
            _ => return Err(Error::Invalid),
        };
        let kind = f.number(5)?;
        let ty = if kind == 11 {
            let target = f.text(6)?.ok_or(Error::Invalid)?;
            if !target.starts_with('.') || f.one(7)?.is_some() { return Err(Error::Invalid); }
            target.to_owned()
        } else {
            if f.one(6)?.is_some() { return Err(Error::Invalid); }
            match kind {
                1 => "double", 2 => "float", 3 => "int64", 4 => "uint64", 5 => "int32",
                6 => "fixed64", 7 => "fixed32", 8 => "bool", 9 => "string", 12 => "bytes",
                13 => "uint32", 15 => "sfixed32", 16 => "sfixed64", 17 => "sint32", 18 => "sint64",
                _ => return Err(Error::Unsupported),
            }.to_owned()
        };
        let default = f.text(7)?.map(str::to_owned);
        message.field(tag, Field { name, ty, label, default, span: r })?;
    }
    if used.len() != groups.len() { return Err(Error::Unsupported); }
    for nested in d.ranges(3) {
        descriptor(raw, nested?, syntax, &name, depth+1, left, out)?;
    }
    message.finish(name, out)
}
