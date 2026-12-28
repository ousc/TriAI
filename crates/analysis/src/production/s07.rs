//! S07: literal CMake modules and POSIX loader calls in captured opaque-pointer
//! LLVM IR. A call site is a syntactic use of a lookup result, never proof
//! that the loader succeeded or that control reached that instruction.
use super::{observation::Id, s01::targets, s04};
pub mod registration;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;
use crate::workspace::frozen::{Frozen, Item};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

/// Frozen host installation map for one selected target. Directories are in
/// effective loader order, including host policy. Never consult this machine.
pub struct Layout {
    pub target: Id,
    pub directories: Vec<String>,
    pub images: BTreeMap<String, Image>,
}

pub struct Image {
    pub cmake_target: String,
    pub library: Id,
    /// Runtime gate, independent of CMake. None means its value is unknown.
    pub enabled: Option<bool>,
}

#[derive(Debug)]
pub enum Error {
    Build(targets::Error),
    Artifact(s04::Error),
    Layout,
    Limit,
}

#[derive(Debug, Clone)]
pub struct Site {
    pub module: Id,
    pub function: usize,
    pub bytes: Range<usize>,
}

#[derive(Debug)]
pub enum Selection {
    Missing,
    Disabled,
    Undeclared,
    Conditional,
    Selected,
}

#[derive(Debug)]
pub struct Opening {
    pub site: Site,
    pub request: String,
    /// Missing paths are dependencies too. The first installed image blocks
    /// fallback even when disabled or when it lacks the requested entry.
    pub searched: Vec<String>,
    pub image: Option<Id>,
    pub declaration: Option<Arc<targets::Path>>,
    pub selection: Selection,
}

#[derive(Debug)]
pub struct Probe {
    pub site: Site,
    pub opening: usize,
    pub entry: String,
    /// Dynamic symbol numbers in the selected S04 image, not IR ordinals.
    pub exports: Vec<usize>,
    pub calls: Vec<Site>,
}

#[derive(Debug)]
pub struct Discovery {
    pub inventory: s04::Inventory,
    pub openings: Vec<Opening>,
    pub probes: Vec<Probe>,
    pub unresolved: Vec<Site>,
}

fn absolute(path: &str) -> bool {
    path.len() <= 4096 && path.starts_with('/') && !path.contains(['\\', '\0', '$'])
        && (path == "/" || path[1..].split('/').all(|p| !matches!(p, "" | "." | "..")))
}

fn declaration(
    frozen: &Frozen, build: &targets::Targets, name: &str, flags: &BTreeMap<String, bool>,
) -> Option<targets::Path> {
    // Only the literal declaration itself establishes plugin eligibility.
    // An unrelated target_sources or a static library is insufficient.
    build.inputs.get(name)?.values().flatten().filter(|path| {
        path.origin.iter().any(|source| {
            let Some(Item::File { bytes, .. }) = frozen.files.get(source.path.as_bytes()) else {
                return false;
            };
            let Some(text) = bytes.get(source.bytes.clone()).and_then(|b| std::str::from_utf8(b).ok())
                else { return false };
            let Some((op, args)) = text.split_once('(') else { return false };
            let mut args = args.split_ascii_whitespace();
            op.trim().eq_ignore_ascii_case("add_library")
                && args.next() == Some(name)
                && matches!(args.next(), Some("MODULE" | "SHARED"))
        })
    }).min_by_key(|p| p.guards.iter().any(|g| flags.get(&g.option) != Some(&g.required))).cloned()
}

fn literal(line: &str) -> Option<(&str, &str)> {
    let (key, body) = line.split_once(" = ")?;
    let (_, array) = body.split_once(" constant [")?;
    let (size, tail) = array.split_once(" x i8] c\"")?;
    let (raw, _) = tail.split_once('"')?;
    let value = raw.strip_suffix("\\00")?;
    (key.starts_with('@') && !value.is_empty() && !value.contains(['\\', '\0'])
        && value.len() <= 4096 && size.parse::<usize>().ok()? == value.len() + 1)
        .then_some((key, value))
}

fn operand(arg: &str) -> Option<&str> {
    let words = arg.trim().strip_prefix("ptr ")?;
    let value = words.split_ascii_whitespace().next_back()?;
    value.starts_with(['@', '%']).then_some(value)
}

fn binary(args: &str) -> Option<(&str, &str)> {
    let (first, second) = args.split_once(',')?;
    if second.contains(',') { return None; }
    Some((operand(first)?, second.trim()))
}

impl Discovery {
    fn scan(&mut self, module: Id, text: &str, layout: &Layout,
        declarations: &BTreeMap<String, Option<Arc<targets::Path>>>, flags: &BTreeMap<String, bool>,
        remaining: &mut usize,
    ) -> Result<(), Error> {
        let mut strings = BTreeMap::new();
        for (key, value) in text.lines().filter_map(literal) {
            if strings.insert(key, value).is_some() { return Err(Error::Layout); }
        }
        let functions = &self.inventory.modules[&module];
        let mut definitions = functions.iter().enumerate().filter(|(_, f)| f.definition);
        let declared = |name: &str| functions.iter().any(|f| !f.definition && f.symbol == name);
        let open = declared("dlopen");
        let lookup = declared("dlsym");
        let mut handles = BTreeMap::<&str, usize>::new();
        let mut pointers = BTreeMap::<&str, usize>::new();
        let mut active = None;
        let mut offset = 0;
        for raw in text.split_inclusive('\n') {
            let start = offset;
            offset += raw.len();
            let line = raw.split(';').next().unwrap_or_default().trim();
            if raw.starts_with("define ") {
                active = definitions.next().map(|(i, _)| i);
                handles.clear();
                pointers.clear();
                continue;
            }
            if line == "}" { active = None; }
            let Some(function) = active else { continue };
            let site = Site { module, function, bytes: start..start + raw.trim_end().len() };
            let (result, op) = line.split_once(" = ").unwrap_or(("", line));
            let op = op.strip_prefix("tail ").or_else(|| op.strip_prefix("notail "))
                .or_else(|| op.strip_prefix("musttail ")).unwrap_or(op);
            let Some(instruction) = op.strip_prefix("call ") else {
                if op.starts_with("invoke ") || op.starts_with("callbr ") {
                    self.unresolved.push(site);
                    handles.clear();
                    pointers.clear();
                }
                continue;
            };
            let parsed = instruction.split_once('(').and_then(|(prefix, args)| {
                Some((prefix.split_ascii_whitespace().next_back()?, args.split_once(')')?.0))
            });
            let Some((callee, args)) = parsed else {
                self.unresolved.push(site);
                continue;
            };
            let assigned = result.starts_with('%');
            match callee {
                "@dlopen" if open => {
                    let Some((name, mode)) = binary(args)
                        .and_then(|(v, m)| Some((*strings.get(v)?, m))) else {
                        self.unresolved.push(site);
                        continue;
                    };
                    let direct = name.contains('/');
                    if !mode.starts_with("i32 ") || direct && !absolute(name)
                        || name.contains('$') || matches!(name, "." | "..") {
                        self.unresolved.push(site);
                        continue;
                    }
                    *remaining = remaining.checked_sub(name.len()).ok_or(Error::Limit)?;
                    let mut opening = Opening {
                        site, request: name.into(), searched: Vec::new(), image: None,
                        declaration: None, selection: Selection::Missing,
                    };
                    let count = if direct { 1 } else { layout.directories.len() };
                    for i in 0..count {
                        let path = if direct { name.to_owned() } else {
                            format!("{}/{}", layout.directories[i].trim_end_matches('/'), name)
                        };
                        *remaining = remaining.checked_sub(path.len()).ok_or(Error::Limit)?;
                        let image = layout.images.get(&path);
                        opening.searched.push(path);
                        let Some(image) = image else { continue };
                        opening.image = Some(image.library);
                        opening.declaration = declarations[&image.cmake_target].clone();
                        opening.selection = match (&opening.declaration, image.enabled) {
                            (_, Some(false)) => Selection::Disabled,
                            (None, _) => Selection::Undeclared,
                            (Some(p), Some(true)) if p.guards.iter()
                                .all(|g| flags.get(&g.option) == Some(&g.required)) => Selection::Selected,
                            _ => Selection::Conditional,
                        };
                        break;
                    }
                    if assigned { handles.insert(result, self.openings.len()); }
                    self.openings.push(opening);
                }
                "@dlsym" if lookup => {
                    let Some((opening, entry)) = binary(args).and_then(|(h, arg)| {
                        Some((*handles.get(h)?, *strings.get(operand(arg)?)?))
                    }) else {
                        self.unresolved.push(site);
                        continue;
                    };
                    *remaining = remaining.checked_sub(entry.len()).ok_or(Error::Limit)?;
                    let image = &self.openings[opening];
                    let mut exports = Vec::new();
                    if let (Selection::Selected, Some(id)) = (&image.selection, image.image) {
                        let symbols = &self.inventory.libraries[&id].symbols;
                        *remaining = remaining.checked_sub(symbols.len()).ok_or(Error::Limit)?;
                        for (i, symbol) in symbols.iter().enumerate() {
                            if symbol.executable && symbol.name.as_slice() == entry.as_bytes() {
                                exports.push(i);
                            }
                        }
                    }
                    if assigned { pointers.insert(result, self.probes.len()); }
                    self.probes.push(Probe { site, opening, entry: entry.into(), exports, calls: vec![] });
                }
                "@dlclose" => {
                    // Alias information may be incomplete. Never carry a
                    // lookup into another load generation across a close.
                    handles.clear();
                    pointers.clear();
                }
                "@dlopen" | "@dlsym" => self.unresolved.push(site),
                _ if callee.starts_with('%') => {
                    if let Some(&probe) = pointers.get(callee) {
                        self.probes[probe].calls.push(site);
                    } else {
                        self.unresolved.push(site);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

pub fn discover(
    frozen: &Frozen, cmake: &str, flags: &BTreeMap<String, bool>, layout: &Layout,
    target: &s04::Target, objects: &BTreeMap<Id, Vec<u8>>,
) -> Result<Discovery, Error> {
    if layout.target != target.id || layout.directories.iter().any(|p| !absolute(p))
        || layout.images.iter().any(|(p, image)| {
            !absolute(p) || p == "/" || !target.libraries.contains_key(&image.library)
        }) {
        return Err(Error::Layout);
    }
    let build = targets::expand(frozen, cmake, flags).map_err(Error::Build)?;
    let inventory = s04::extract(target, objects).map_err(Error::Artifact)?;
    let mut declarations = BTreeMap::new();
    for image in layout.images.values() {
        declarations.entry(image.cmake_target.clone())
            .or_insert_with(|| declaration(frozen, &build, &image.cmake_target, flags).map(Arc::new));
    }
    let mut result = Discovery { inventory, openings: vec![], probes: vec![], unresolved: vec![] };
    let mut remaining = 16 * 1024 * 1024;
    for &module in &target.callers {
        let text = std::str::from_utf8(&objects[&module]).map_err(|_| Error::Layout)?;
        result.scan(module, text, layout, &declarations, flags, &mut remaining)?;
    }
    Ok(result)
}
