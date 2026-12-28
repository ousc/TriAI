//! S04 static observations from the effective S01 link inputs. Never open a
//! library, invoke a compiler, or infer R31 from a spelling match. Archives
//! contain exact textual LLVM IR and ELF shared objects, not projected rows.
use super::observation::Id;
pub mod abi;
pub mod agent;
pub mod handles;
pub mod incremental;
pub mod pipeline;
pub mod verify;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

/// Supplied by the host after target selection. Each library has its own set
/// of contributing native modules. Unselected objects in the archive are inert.
pub struct Target {
    pub id: Id,
    pub triple: String,
    pub callers: BTreeSet<Id>,
    pub libraries: BTreeMap<Id, BTreeSet<Id>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Missing,
    Digest,
    Architecture,
    Unsupported,
    Invalid,
    Limit,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Function {
    pub module: Id,
    pub span: Range<usize>,
    /// Exact linkage spelling; never demangle to form an identity.
    pub symbol: String,
    pub definition: bool,
    pub visible: bool,
    pub convention: String,
    pub result: String,
    /// Includes attributes, hidden parameters, varargs and value names.
    /// Layout and parameter lowering belong to the ABI pass.
    pub parameters: String,
    /// Subprogram metadata in the same IR object (name, file ID and line).
    /// This is not an address-to-source proof for a loaded image.
    pub debug: Option<Range<usize>>,
}

#[derive(Debug)]
pub struct Symbol {
    pub span: Range<usize>,
    pub name: Vec<u8>,
    pub address: u64,
    pub size: u64,
    pub kind: u8,
    pub binding: u8,
    pub visibility: u8,
    pub version_index: u16,
    pub version: Option<Vec<u8>>,
    pub version_hidden: bool,
    pub defined: bool,
    pub executable: bool,
}

#[derive(Debug)]
pub struct Relocation {
    pub span: Range<usize>,
    pub offset: u64,
    pub kind: u32,
    pub symbol_index: usize,
    pub addend: Option<i64>,
}

#[derive(Debug)]
pub struct Library {
    pub modules: BTreeSet<Id>,
    /// Indexed by ELF dynamic symbol number, including zero and imports.
    pub symbols: Vec<Symbol>,
    pub relocations: Vec<Relocation>,
    pub debug_sections: Vec<Range<usize>>,
    /// Dynamic symbol number -> matching active IR definitions. Keep
    /// ambiguity; loader, callsite and layout verification are separate.
    pub candidates: BTreeMap<usize, Vec<(Id, usize)>>,
}

#[derive(Debug)]
pub struct Inventory {
    pub target: Id,
    pub triple: String,
    pub callers: BTreeSet<Id>,
    pub modules: BTreeMap<Id, Vec<Function>>,
    pub libraries: BTreeMap<Id, Library>,
}

/// One possible correspondence. Keep the library key and symbol number:
/// distinct libraries may expose precisely the same spelling and version.
#[derive(Debug)]
pub struct Candidate<'a> {
    pub library: Id,
    pub number: usize,
    pub symbol: &'a Symbol,
    pub implementation: &'a Function,
}

impl Inventory {
    /// Narrow a caller declaration by linkage spelling and convention.
    /// The ABI pass must still validate all slots, types and return layouts.
    pub fn candidates(&self, caller: Id, index: usize) -> Result<Vec<Candidate<'_>>> {
        if !self.callers.contains(&caller) { return Err(Error::Missing); }
        let declaration = self.modules.get(&caller).and_then(|m| m.get(index))
            .ok_or(Error::Missing)?;
        if declaration.definition || !declaration.visible { return Ok(Vec::new()); }
        let mut matches = Vec::new();
        for (id, library) in &self.libraries {
            for (&number, definitions) in &library.candidates {
                let symbol = library.symbols.get(number).ok_or(Error::Invalid)?;
                if !symbol.executable || symbol.name != declaration.symbol.as_bytes() { continue; }
                for (module, row) in definitions {
                    let implementation = self.modules.get(module).and_then(|m| m.get(*row))
                        .ok_or(Error::Invalid)?;
                    if implementation.convention == declaration.convention {
                        matches.push(Candidate { library:*id, number, symbol, implementation });
                    }
                }
            }
        }
        Ok(matches)
    }
}

fn object(objects: &BTreeMap<Id, Vec<u8>>, id: Id) -> Result<&[u8]> {
    let bytes = objects.get(&id).ok_or(Error::Missing)?;
    if bytes.len() > 256 * 1024 * 1024 { return Err(Error::Limit); }
    if Id::from(Sha256::digest(bytes)) != id { return Err(Error::Digest); }
    Ok(bytes)
}

fn machine(triple: &str) -> Result<u16> {
    if !triple.split('-').any(|s| s == "linux") { return Err(Error::Unsupported); }
    match triple.split('-').next() {
        Some("x86_64") => Ok(62),
        Some("aarch64") => Ok(183),
        Some("riscv64") => Ok(243),
        _ => Err(Error::Unsupported),
    }
}

fn ir(id: Id, bytes: &[u8], triple: &str) -> Result<Vec<Function>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
    let mut target = None;
    let mut metadata = BTreeMap::new();
    let mut lines = Vec::new();
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end();
        let span = start..start + line.len();
        start += raw.len();
        if let Some(value) = line.strip_prefix("target triple = ") {
            if target.replace(value).is_some() { return Err(Error::Invalid); }
        } else if line.starts_with('!') {
            if let Some((index, body)) = line.split_once(" = ") {
                if body.strip_prefix("distinct ").unwrap_or(body).starts_with("!DISubprogram(")
                    && metadata.insert(index, span).is_some() {
                    return Err(Error::Invalid);
                }
            }
        } else if line.starts_with("declare ") || line.starts_with("define ") {
            if lines.len() >= 100_000 || line.len() > 65536 { return Err(Error::Limit); }
            lines.push((line, span));
        }
    }
    let expected = format!("\"{triple}\"");
    if target != Some(expected.as_str()) { return Err(Error::Architecture); }
    let mut functions = Vec::new();
    for (line, span) in lines {
        let (prefix, tail) = line.split_once('@').ok_or(Error::Unsupported)?;
        let (symbol, signature) = tail.split_once('(').ok_or(Error::Unsupported)?;
        // No guessing at quoted escape sequences or target-specific aliases.
        let symbol = symbol.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(symbol);
        if symbol.is_empty() || symbol.contains(['"', '\\']) || symbol.chars().any(char::is_control) {
            return Err(Error::Unsupported);
        }
        let mut depth = 1usize;
        let mut close = None;
        for (index, byte) in signature.bytes().enumerate() {
            match byte {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 { close = Some(index); break; }
                }
                b'"' => return Err(Error::Unsupported),
                _ => {}
            }
        }
        let end = close.ok_or(Error::Unsupported)?;
        let suffix = &signature[end + 1..];
        let debug = suffix.split_once("!dbg ").and_then(|(_, tail)| tail.split_ascii_whitespace().next())
            .and_then(|idx| metadata.get(idx)).cloned();
        let mut visible = true;
        let mut convention = "ccc".to_owned();
        let mut words = prefix.split_ascii_whitespace().skip(1).peekable();
        while let Some(word) = words.peek().copied() {
            match word {
                "internal" | "private" | "hidden" | "available_externally" | "extern_weak" => visible = false,
                "cc" => {
                    words.next();
                    let n = words.next().ok_or(Error::Unsupported)?;
                    convention = format!("cc {}", n.parse::<u32>().map_err(|_| Error::Unsupported)?);
                    continue;
                }
                s if s.ends_with("cc") || matches!(s, "win64cc" | "spir_func" | "spir_kernel"
                    | "ptx_kernel" | "ptx_device" | "amdgpu_kernel") => convention = s.to_owned(),
                "external" | "dso_local" | "dso_preemptable" | "default" | "protected" |
                "weak" | "weak_odr" | "linkonce" | "linkonce_odr" | "unnamed_addr" => {}
                _ => break,
            }
            words.next();
        }
        let result = words.collect::<Vec<_>>().join(" ");
        if result.is_empty() { return Err(Error::Invalid); }
        functions.push(Function {
            module:id, span, symbol:symbol.to_owned(), definition:line.starts_with("define "),
            visible, convention, result, parameters:signature[..end].to_owned(), debug,
        });
    }
    Ok(functions)
}

fn fixed<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N]> {
    bytes.get(offset..).and_then(|b| b.get(..N)).and_then(|b| b.try_into().ok()).ok_or(Error::Invalid)
}
fn word(b: &[u8], i: usize) -> Result<u16> { Ok(u16::from_le_bytes(fixed(b, i)?)) }
fn dword(b: &[u8], i: usize) -> Result<u32> { Ok(u32::from_le_bytes(fixed(b, i)?)) }
fn quad(b: &[u8], i: usize) -> Result<u64> { Ok(u64::from_le_bytes(fixed(b, i)?)) }
fn offset(b: &[u8], i: usize) -> Result<usize> { usize::try_from(quad(b, i)?).map_err(|_| Error::Invalid) }
fn block(b: &[u8], pos: usize, size: usize) -> Result<&[u8]> {
    b.get(pos..).and_then(|b| b.get(..size)).ok_or(Error::Invalid)
}
fn string(table: &[u8], pos: u32) -> Result<&[u8]> {
    let tail = table.get(pos as usize..).ok_or(Error::Invalid)?;
    let end = tail.iter().take(4097).position(|&b| b == 0).ok_or(Error::Invalid)?;
    Ok(&tail[..end])
}

struct Section<'a> {
    kind: u32,
    link: usize,
    address: u64,
    flags: u64,
    stride: usize,
    start: usize,
    data: &'a [u8],
}

fn versions(data: &[u8], strings: &[u8]) -> Result<BTreeMap<u16, Vec<u8>>> {
    let mut map = BTreeMap::new();
    let mut tail = data;
    loop {
        if word(tail, 0)? != 1 || word(tail, 6)? == 0 { return Err(Error::Invalid); }
        let index = word(tail, 4)?;
        let aux = dword(tail, 12)? as usize;
        let next = dword(tail, 16)? as usize;
        let record = if next == 0 { tail } else { block(tail, 0, next)? };
        if aux < 20 { return Err(Error::Invalid); }
        let name = string(strings, dword(block(record, aux, 8)?, 0)?)?;
        if name.is_empty() || map.len() >= 4096 || map.insert(index, name.to_vec()).is_some() {
            return Err(Error::Invalid);
        }
        if next == 0 { break; }
        tail = tail.get(next..).ok_or(Error::Invalid)?;
    }
    Ok(map)
}

fn elf(bytes: &[u8], arch: u16) -> Result<Library> {
    if !bytes.starts_with(b"\x7fELF\x02\x01\x01") || word(bytes, 16)? != 3
        || word(bytes, 18)? != arch || dword(bytes, 20)? != 1 {
        return Err(Error::Architecture);
    }
    if word(bytes, 52)? != 64 || word(bytes, 54)? != 56 || word(bytes, 58)? != 64 {
        return Err(Error::Unsupported);
    }
    let phnum = word(bytes, 56)? as usize;
    let shnum = word(bytes, 60)? as usize;
    if phnum > 512 || shnum > 16384 { return Err(Error::Limit); }
    let mut loads = Vec::new();
    let mut dynamic = None;
    for ph in block(bytes, offset(bytes, 32)?, phnum*56)?.chunks_exact(56) {
        match dword(ph, 0)? {
            1 if dword(ph, 4)? & 1 != 0 => {
                let size = quad(ph, 32)?;
                let start = offset(ph, 8)?;
                block(bytes, start, offset(ph, 32)?)?;
                loads.push((quad(ph, 16)?, size, start));
            }
            2 => {
                let data = block(bytes, offset(ph, 8)?, offset(ph, 32)?)?;
                if data.len() > 65536 || dynamic.replace(data).is_some() { return Err(Error::Invalid); }
            }
            _ => {}
        }
    }
    let mut tags = BTreeMap::new();
    let mut terminated = false;
    for pair in dynamic.ok_or(Error::Invalid)?.chunks_exact(16) {
        let tag = quad(pair, 0)?;
        if tag == 0 { terminated = true; break; }
        if matches!(tag, 5 | 6 | 11 | 0x6ffffff0 | 0x6ffffffc)
            && tags.insert(tag, quad(pair, 8)?).is_some() { return Err(Error::Invalid); }
    }
    if !terminated || tags.get(&11) != Some(&24) { return Err(Error::Invalid); }
    let headers = block(bytes, offset(bytes, 40)?, shnum*64)?;
    let names = block(headers, word(bytes, 62)? as usize*64, 64)?;
    let names = block(bytes, offset(names, 24)?, offset(names, 32)?)?;
    let mut sections = Vec::new();
    let mut debug_sections = Vec::new();
    let mut dynsym = None;
    for (i, sh) in headers.chunks_exact(64).enumerate() {
        let name = string(names, dword(sh, 0)?)?;
        let kind = dword(sh, 4)?;
        let start = offset(sh, 24)?;
        let data = if kind == 8 { &[][..] } else { block(bytes, start, offset(sh, 32)?)? };
        if kind == 11 && dynsym.replace(i).is_some() { return Err(Error::Invalid); }
        if name.starts_with(b".debug_") || name.starts_with(b".zdebug_") {
            debug_sections.push(start..start+data.len());
        }
        sections.push(Section { kind, link:dword(sh, 40)? as usize, address:quad(sh, 16)?,
            flags:quad(sh, 8)?, stride:offset(sh, 56)?, start, data });
    }
    let idx = dynsym.ok_or(Error::Unsupported)?;
    let table = &sections[idx];
    let strings = sections.get(table.link).ok_or(Error::Invalid)?;
    if table.stride != 24 || table.data.len() % 24 != 0 || strings.kind != 3
        || tags.get(&6) != Some(&table.address) || tags.get(&5) != Some(&strings.address) {
        return Err(Error::Invalid);
    }
    let count = table.data.len()/24;
    if count > 200_000 { return Err(Error::Limit); }
    let mut versym = None;
    let mut definitions = None;
    let mut relocations = Vec::new();
    for section in &sections {
        match section.kind {
            0x6fffffff => {
                if section.link != idx || section.data.len() != 2*count
                    || tags.get(&0x6ffffff0) != Some(&section.address)
                    || versym.replace(section.data).is_some() { return Err(Error::Invalid); }
            }
            0x6ffffffd => {
                if section.link != table.link || definitions.is_some()
                    || tags.get(&0x6ffffffc) != Some(&section.address) { return Err(Error::Invalid); }
                definitions = Some(versions(section.data, strings.data)?);
            }
            4 | 9 if section.link == idx => {
                let stride = if section.kind == 4 { 24 } else { 16 };
                if section.stride != stride || section.data.len() % stride != 0 { return Err(Error::Invalid); }
                for (i, rec) in section.data.chunks_exact(stride).enumerate() {
                    if relocations.len() >= 500_000 { return Err(Error::Limit); }
                    let start = section.start + i*stride;
                    let symbol_index = dword(rec, 12)? as usize;
                    if symbol_index >= count { return Err(Error::Invalid); }
                    relocations.push(Relocation {span:start..start+stride, offset:quad(rec, 0)?,
                        kind:dword(rec, 8)?, symbol_index,
                        addend:if stride == 24 { Some(i64::from_le_bytes(fixed(rec, 16)?)) } else { None },
                    });
                }
            }
            _ => {}
        }
    }
    if tags.contains_key(&0x6ffffff0) != versym.is_some()
        || tags.contains_key(&0x6ffffffc) != definitions.is_some()
        || (definitions.is_some() && versym.is_none()) { return Err(Error::Invalid); }
    let mut symbols = Vec::new();
    let mut budget = 32 * 1024 * 1024usize;
    for (i, entry) in table.data.chunks_exact(24).enumerate() {
        let version_id = match versym { Some(data) => word(data, i*2)?, None => 1 };
        let version_index = version_id & 0x7fff;
        let version_hidden = version_id & 0x8000 != 0;
        let version = definitions.as_ref().and_then(|m| m.get(&version_index)).filter(|_| version_index > 1);
        let name = string(strings.data, dword(entry, 0)?)?;
        budget = budget.checked_sub(name.len() + version.map_or(0, Vec::len)).ok_or(Error::Limit)?;
        let info = entry[4];
        let binding = info >> 4;
        let kind = info & 15;
        let visibility = entry[5] & 3;
        let address = quad(entry, 8)?;
        let size = quad(entry, 16)?;
        let section_id = word(entry, 6)? as usize;
        let executable = kind == 2 && matches!(binding, 1 | 2) && matches!(visibility, 0 | 3)
            && section_id != 0 && !name.is_empty() && !version_hidden
            && (version_index == 1 || version.is_some())
            && sections.get(section_id).is_some_and(|s| {
                if s.kind != 1 || s.flags & 6 != 6 { return false; }
                let Some(delta) = address.checked_sub(s.address) else { return false };
                let Some(end) = delta.checked_add(size.max(1)) else { return false };
                end <= s.data.len() as u64 && loads.iter().any(|&(base, len, start)| {
                    address.checked_sub(base).is_some_and(|pos| {
                        pos.checked_add(size.max(1)).is_some_and(|n| n <= len)
                            && start as u64 + pos == s.start as u64 + delta
                    })
                })
            });
        let start = table.start + i*24;
        symbols.push(Symbol {span:start..start+24, name:name.to_vec(), address, size,
            kind, binding, visibility, version_index, version:version.cloned(), version_hidden,
            defined:section_id != 0, executable});
    }
    Ok(Library { modules:BTreeSet::new(), symbols, relocations, debug_sections, candidates:BTreeMap::new() })
}

/// All selected objects must still match their content keys. Failing to parse
/// an artifact is not a certificate that its exported set is empty.
pub fn extract(target: &Target, objects: &BTreeMap<Id, Vec<u8>>) -> Result<Inventory> {
    let arch = machine(&target.triple)?;
    let mut modules = BTreeMap::new();
    let mut libraries = BTreeMap::new();
    let mut matches_left = 250_000usize;
    for id in target.callers.iter().chain(target.libraries.values().flatten()) {
        if let std::collections::btree_map::Entry::Vacant(slot) = modules.entry(*id) {
            slot.insert(ir(*id, object(objects, *id)?, &target.triple)?);
        }
    }
    for (&id, selected) in &target.libraries {
        let mut library = elf(object(objects, id)?, arch)?;
        library.modules.clone_from(selected);
        let mut definitions: BTreeMap<&[u8], Vec<(Id, usize)>> = BTreeMap::new();
        for module in selected {
            for (i, function) in modules[module].iter().enumerate() {
                if function.definition && function.visible {
                    definitions.entry(function.symbol.as_bytes()).or_default().push((*module, i));
                }
            }
        }
        for (i, symbol) in library.symbols.iter().enumerate() {
            if !symbol.executable { continue; }
            if let Some(items) = definitions.get(symbol.name.as_slice()) {
                matches_left = matches_left.checked_sub(items.len()).ok_or(Error::Limit)?;
                library.candidates.insert(i, items.clone());
            }
        }
        libraries.insert(id, library);
    }
    Ok(Inventory { target:target.id, triple:target.triple.clone(), callers:target.callers.clone(),
        modules, libraries })
}
