//! S14 source anchors. A snapshot identifies the extraction context; the
//! separate applicability pass decides which normative statements apply.
use super::observation::{Honey, Id};
use crate::{
    annotations, compiler::Archive, contract::{Analyzer, Checked, Input, Language},
    documents::{Fragment, Kind, Revision}, workspace::frozen::{Frozen, Item},
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};
use triai_core::{
    package::{Error, History, Nat, Package, identity_key},
    workspace::{Change, Snapshot},
};

const VERSION: &str = "triai-s14/1";

pub mod terms;
pub mod decisions;
pub mod agent;
pub mod verify;
pub mod incremental;
pub mod pipeline;

/// A file from the authorized tree, checked against the selected dependency
/// slot and commit. An overlay must not be silently read as the committed file.
pub struct Document<'a> {
    workspace: &'a Snapshot,
    slot: Option<&'a str>,
    target: &'a str,
    path: &'a str,
    text: &'a str,
    revision: &'a str,
    tree: &'a str,
    key: String,
    object: Id,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize)]
pub enum Block {
    Heading(u8), Paragraph, Quote, List, Item, Table, Header, Row, Cell, Code, Comment,
}

#[derive(Debug)]
pub struct Anchor {
    pub id: Id,
    pub block: Block,
    pub bytes: Range<usize>,
    pub parent: Option<Id>,
    pub section: Option<Id>,
    pub title: Option<String>,
    pub honey: Honey,
}

#[derive(Debug)]
pub struct Reference {
    pub owner: Id,
    pub section: Option<Id>,
    pub bytes: Range<usize>,
    pub destination: String,
}

pub struct Example {
    pub language: Option<Language>,
    /// The virtual file can differ from the raw Markdown slice (e.g. quoted
    /// code). Keep each parser chunk's origin instead of inventing offsets.
    pub body: Vec<u8>,
    pub chunks: Vec<(Range<usize>, Range<usize>)>,
}

pub struct Markdown<'a> {
    source: Document<'a>,
    anchors: BTreeMap<Id, Anchor>,
    order: Vec<Id>,
    links: Vec<Reference>,
    examples: BTreeMap<Id, Example>,
}

impl<'a> Document<'a> {
    pub fn open(
        frozen: &'a Frozen, workspace: &'a Snapshot, slot: Option<&'a str>,
        target: &'a str, path: &'a str,
    ) -> Result<Self, Error> {
        let (mount, revision) = match slot {
            Some(s) => (
                workspace.inputs().dependencies.get(s).ok_or(Error::BadSource)?,
                workspace.dependency(s).ok_or(Error::BadSource)?,
            ),
            None => (&workspace.inputs().root, workspace.root()),
        };
        let pinned = frozen.revision.as_ref().ok_or(Error::BadSource)?;
        if mount != &frozen.entry.mount || revision.commit != pinned.commit
            || revision.tree != pinned.tree || target.trim().is_empty()
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
        {
            return Err(Error::BadSource);
        }
        let Some(Item::File { bytes, .. }) = frozen.files.get(path.as_bytes()) else {
            return Err(Error::BadSource);
        };
        match revision.changes.get(path.as_bytes()) {
            None => {}
            Some(Change::File { bytes: actual, .. }) if actual == bytes => {}
            _ => return Err(Error::BadSource),
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Error::BadSource)?;
        let key = identity_key(&[mount.repository.as_str(), slot.unwrap_or(""), path]);
        Ok(Self {
            workspace, slot, target, path, text, key, revision: &revision.commit,
            tree: &revision.tree, object: Sha256::digest(bytes).into(),
        })
    }

    fn revision(&self) -> Revision<'_> {
        Revision { document: &self.key, revision: self.revision, producer: VERSION,
            original: self.text.as_bytes() }
    }

    /// Use only an independently authorized compiler report and sidecar.
    /// from_export checks the source digest, invocation, symbol locations and
    /// span boundaries, preserving unresolved attachments as diagnostics.
    pub fn comments(
        &self, archive: &Archive, sidecar: &[u8], document: &Nat,
        authorize: impl FnOnce(&Archive, &[u8]) -> bool,
        declaration: impl FnMut(&Range<usize>) -> Option<Nat>,
    ) -> Result<annotations::Anchors, Error> {
        let (tag, ext) = match archive.language {
            Language::Cangjie => ("cangjie", ".cj"),
            Language::ArkTs => ("arkts", ".ets"),
        };
        let path = serde_json::to_string(self.path.as_bytes()).map_err(|_| Error::BadSource)?;
        let key = identity_key(&[tag, self.slot.unwrap_or(""), self.revision, self.tree, &path]);
        let call = &archive.invocation;
        if !self.path.ends_with(ext) || call.workspace_fingerprint != self.workspace.fingerprint()
            || call.target != self.target || call.source_key != key || call.source_digest != self.object
            || !authorize(archive, sidecar)
        {
            return Err(Error::BadSource);
        }
        annotations::from_export(archive, self.text, sidecar, document, declaration)
            .map_err(|_| Error::BadSource)
    }

    pub fn markdown(self) -> Result<Markdown<'a>, Error> {
        let text = self.text;
        let scope = serde_json::to_vec(&(VERSION, self.workspace.fingerprint(), self.target,
            &self.key, self.revision, self.object)).map_err(|_| Error::BadSource)?;
        let scope: Id = Sha256::digest(scope).into();
        let mut doc = Markdown { source: self, anchors: BTreeMap::new(), order: Vec::new(),
            links: Vec::new(), examples: BTreeMap::new() };
        let mut parent = None;
        let mut stack = Vec::new();
        let mut sections: Vec<(u8, Id, Option<Id>)> = Vec::new();
        let mut heading = None::<(Id, String)>;
        let mut code = None;
        let options = Options::ENABLE_HEADING_ATTRIBUTES | Options::ENABLE_TABLES;
        for (event, bytes) in Parser::new_ext(text, options).into_offset_iter() {
            let mut section = sections.last().map(|s| s.1);
            match event {
                Event::Start(tag) => {
                    stack.push(parent);
                    let mut title = None;
                    let mut language = None;
                    let kind = match tag {
                        Tag::Heading { level, id, .. } => {
                            let depth = level as u8;
                            while sections.last().is_some_and(|s| s.2 == parent && s.0 >= depth) {
                                sections.pop();
                            }
                            section = sections.last().map(|s| s.1);
                            title = id.map(|s| s.to_string()).filter(|s| !s.trim().is_empty());
                            Block::Heading(depth)
                        }
                        Tag::Paragraph => Block::Paragraph,
                        Tag::BlockQuote(_) => Block::Quote,
                        Tag::List(_) => Block::List,
                        Tag::Item => Block::Item,
                        Tag::Table(_) => Block::Table,
                        Tag::TableHead => Block::Header,
                        Tag::TableRow => Block::Row,
                        Tag::TableCell => Block::Cell,
                        Tag::CodeBlock(kind) => {
                            if let CodeBlockKind::Fenced(info) = kind {
                                language = match info.split_whitespace().next().unwrap_or("").to_ascii_lowercase().as_str() {
                                    "cj" | "cangjie" => Some(Language::Cangjie),
                                    "ets" | "arkts" => Some(Language::ArkTs),
                                    _ => None,
                                };
                            }
                            Block::Code
                        }
                        Tag::Link { dest_url, .. } => {
                            let owner = parent.ok_or(Error::BadSource)?;
                            doc.links.push(Reference { owner, section, bytes, destination: dest_url.to_string() });
                            continue;
                        }
                        _ => continue,
                    };
                    // Empty table cells have no quotable byte range.
                    if kind == Block::Cell && bytes.is_empty() { continue; }
                    let id = doc.add(scope, kind, bytes, parent, section, title)?;
                    if let Block::Heading(depth) = kind {
                        sections.push((depth, id, parent));
                        heading = Some((id, String::new()));
                    } else if kind == Block::Code {
                        doc.examples.insert(id, Example { language, body: Vec::new(), chunks: Vec::new() });
                        code = Some(id);
                    }
                    parent = Some(id);
                }
                Event::Text(value) | Event::Code(value) => {
                    if let Some((_, title)) = &mut heading { title.push_str(&value); }
                    if let Some(id) = code {
                        let example = doc.examples.get_mut(&id).ok_or(Error::BadSource)?;
                        let start = example.body.len();
                        example.body.extend_from_slice(value.as_bytes());
                        example.chunks.push((start..example.body.len(), bytes));
                    }
                }
                Event::End(end) => {
                    if let TagEnd::Heading(_) = end {
                        let (id, label) = heading.take().ok_or(Error::BadSource)?;
                        let anchor = doc.anchors.get_mut(&id).ok_or(Error::BadSource)?;
                        if anchor.title.is_none() && !label.trim().is_empty() {
                            anchor.title = Some(label.trim().to_owned());
                        }
                    }
                    if end == TagEnd::CodeBlock { code = None; }
                    let prior = stack.pop().ok_or(Error::BadSource)?;
                    if prior != parent {
                        while sections.last().is_some_and(|s| s.2 == parent) { sections.pop(); }
                    }
                    parent = prior;
                }
                Event::Html(value) | Event::InlineHtml(value) if value.trim_start().starts_with("<!--") => {
                    doc.add(scope, Block::Comment, bytes, parent, section, None)?;
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some((_, label)) = &mut heading { label.push(' '); }
                }
                _ => {}
            }
        }
        if !stack.is_empty() || code.is_some() || heading.is_some() { return Err(Error::BadSource); }
        Ok(doc)
    }
}

impl Markdown<'_> {
    pub fn context(&self) -> (&Snapshot, Option<&str>, &str, &str) {
        (self.source.workspace, self.source.slot, self.source.target, self.source.path)
    }

    fn add(&mut self, scope: Id, block: Block, bytes: Range<usize>, parent: Option<Id>,
        section: Option<Id>, title: Option<String>) -> Result<Id, Error> {
        if self.source.text.get(bytes.clone()).is_none_or(str::is_empty) {
            return Err(Error::BadSource);
        }
        let id: Id = Sha256::digest(serde_json::to_vec(&(scope, block, &bytes, parent, section))
            .map_err(|_| Error::BadSource)?).into();
        let honey = Honey::Source { revision: self.source.revision.to_owned(),
            object: self.source.object, start: bytes.start as u64, end: bytes.end as u64 };
        let anchor = Anchor { id, block, bytes, parent, section, title, honey };
        if self.anchors.insert(id, anchor).is_some() { return Err(Error::BadSource); }
        self.order.push(id);
        Ok(id)
    }

    pub fn anchors(&self) -> impl Iterator<Item = &Anchor> {
        self.order.iter().map(|id| &self.anchors[id])
    }

    pub fn references(&self) -> &[Reference] { &self.links }

    pub fn quote(&self, id: Id) -> Option<&[u8]> {
        self.source.text.as_bytes().get(self.anchors.get(&id)?.bytes.clone())
    }

    pub fn example(&self, id: Id) -> Option<&Example> { self.examples.get(&id) }

    /// Only the established range and heading predicates cross the document
    /// boundary. Section hierarchy and virtual file scopes stay local.
    pub fn project(&self, history: &History, release: &str) -> Result<Package, Error> {
        let fragments = self.anchors().map(|a| Fragment {
            kind: match a.block {
                Block::Heading(_) => Kind::Heading,
                Block::Quote => Kind::Quote,
                Block::Code => Kind::Code,
                _ => Kind::Paragraph,
            },
            bytes: a.bytes.clone(),
            anchor: a.title.clone(),
        }).collect::<Vec<_>>();
        self.source.revision().project(history, release, &fragments)
    }

    /// Never run examples. Each recognized fence is a separate virtual input,
    /// even when two bodies and their spelling tables are byte-identical.
    pub fn analyze_example(&self, id: Id, adapter: &dyn Analyzer, producer: &str, version: &str)
        -> Result<ExampleScope, Error>
    {
        let example = self.example(id).ok_or(Error::BadSource)?;
        let language = example.language.ok_or(Error::BadSource)?;
        let ext = match language { Language::Cangjie => "cj", Language::ArkTs => "ets" };
        let path = format!("examples/{:x}.{ext}", Sha256::digest(id));
        let checked = Input {
            workspace: self.source.workspace, slot: self.source.slot, target: self.source.target,
            language, path: path.as_bytes(), bytes: &example.body, producer, version,
        }.run(adapter).map_err(|_| Error::BadSource)?;
        Ok(ExampleScope { id, checked })
    }
}

/// An occurrence number alone is not an identity across virtual files.
pub struct ExampleScope {
    id: Id,
    checked: Checked,
}

impl ExampleScope {
    pub fn checked(&self) -> &Checked { &self.checked }

    /// Exact lexical scope and namespace only. A syntactic candidate is not
    /// a completeScope certificate, an R10 binding or a runtime observation.
    pub fn local_candidates(&self, reference: (Id, Nat)) -> Result<BTreeSet<(Id, Nat)>, Error> {
        if reference.0 != self.id { return Err(Error::BadSource); }
        let facts = &self.checked.report().facts;
        let mut scopes = BTreeSet::new();
        let mut spellings = BTreeSet::new();
        for ((name, args), _) in facts {
            match (name.as_str(), args.as_slice()) {
                ("lexical", [occ, scope, role]) if occ == &reference.1 && role == &Nat::from(1) => {
                    scopes.insert(scope);
                }
                ("spelling", [occ, token, namespace]) if occ == &reference.1 => {
                    spellings.insert((token, namespace));
                }
                _ => {}
            }
        }
        if scopes.len() != 1 || spellings.len() != 1 { return Err(Error::BadSource); }
        let mut declarations = BTreeSet::new();
        let mut named = BTreeSet::new();
        for ((name, args), _) in facts {
            match (name.as_str(), args.as_slice()) {
                ("lexical", [occ, scope, role]) if scopes.contains(scope) && role == &Nat::from(0) => {
                    declarations.insert(occ);
                }
                ("spelling", [occ, token, namespace]) if spellings.contains(&(token, namespace)) => {
                    named.insert(occ);
                }
                _ => {}
            }
        }
        Ok(declarations.intersection(&named).map(|id| (self.id, Nat::clone(*id))).collect())
    }
}
