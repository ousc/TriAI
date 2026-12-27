//! Validated incremental syntax parsing. Callers supply the bytes for the
//! complete next revision. An edit is a reuse hint, never the source of truth.
//! No successful parse certifies name lookup or type coverage.
use crate::contract::Diagnostic;
use std::ops::Range;
use tree_sitter::{
    InputEdit, LANGUAGE_VERSION, Language, MIN_COMPATIBLE_LANGUAGE_VERSION, Parser, Point, Tree,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Abi { expected: usize, actual: usize },
    Load,
    MissingIdentity,
    FileTooLarge,
    InvalidUtf8 { valid_up_to: usize },
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Incremental,
    RebuiltGrammar,
    RebuiltVersion,
    RebuiltOffsets,
}

/// The file key includes workspace, target, mount slot and path. Revision
/// identifies the input bytes, including overlays to committed files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub file: Vec<u8>,
    pub revision: String,
}

pub struct Parsed {
    version: Version,
    grammar: String,
    source: String,
    tree: Tree,
    diagnostics: Vec<Diagnostic>,
    mode: Mode,
}

impl Parsed {
    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
}

/// One splice at old.start. The untouched prefix and suffix must match
/// exactly, even if the edited region happens to keep its original length.
pub struct Edit<'a> {
    pub previous: &'a Parsed,
    pub expected_base: &'a Version,
    pub old: Range<usize>,
    pub new_end: usize,
}

fn point(prefix: &str) -> Point {
    Point {
        row: prefix.bytes().filter(|b| *b == b'\n').count(),
        column: prefix
            .rsplit_once('\n')
            .map_or(prefix.len(), |(_, tail)| tail.len()),
    }
}

impl Edit<'_> {
    fn prepare(&self, next: &str) -> Option<InputEdit> {
        let old = self.previous.source();
        let prefix = old.get(..self.old.start)?;
        old.get(self.old.clone())?;
        next.get(self.old.start..self.new_end)?;
        if !next.starts_with(prefix) || old[self.old.end..] != next[self.new_end..] {
            return None;
        }
        Some(InputEdit {
            start_byte: self.old.start,
            old_end_byte: self.old.end,
            new_end_byte: self.new_end,
            start_position: point(prefix),
            old_end_position: point(&old[..self.old.end]),
            new_end_position: point(&next[..self.new_end]),
        })
    }
}

pub struct Syntax {
    parser: Parser,
    language: Language,
    grammar: String,
}

impl Syntax {
    /// Pass the verified grammar revision from the source lock, not a
    /// language display name. Different revisions can have the same ABI.
    pub fn load(language: Language, revision: &str, expected_abi: usize) -> Result<Self, Error> {
        if revision.trim().is_empty() {
            return Err(Error::MissingIdentity);
        }
        let actual = language.abi_version();
        if actual != expected_abi
            || !(MIN_COMPATIBLE_LANGUAGE_VERSION..=LANGUAGE_VERSION).contains(&actual)
        {
            return Err(Error::Abi {
                expected: expected_abi,
                actual,
            });
        }
        let mut parser = Parser::new();
        parser.set_language(&language).map_err(|_| Error::Load)?;
        if parser.language().as_deref() != Some(&language) {
            return Err(Error::Load);
        }
        Ok(Self {
            parser,
            language,
            grammar: revision.to_owned(),
        })
    }

    fn reuse(&self, version: &Version, text: &str, edit: Edit<'_>) -> Result<Tree, Mode> {
        let old = edit.previous;
        if self.grammar != old.grammar || *old.tree.language() != self.language {
            return Err(Mode::RebuiltGrammar);
        }
        if old.version() != edit.expected_base
            || old.version.file != version.file
            || (old.version == *version && old.source() != text)
        {
            return Err(Mode::RebuiltVersion);
        }
        let splice = edit.prepare(text).ok_or(Mode::RebuiltOffsets)?;
        // Keep the prior published tree intact for readers of the old release.
        let mut tree = old.tree.clone();
        tree.edit(&splice);
        Ok(tree)
    }

    pub fn parse(
        &mut self,
        version: Version,
        bytes: &[u8],
        edit: Option<Edit<'_>>,
    ) -> Result<Parsed, Error> {
        if version.file.is_empty() || version.revision.trim().is_empty() {
            return Err(Error::MissingIdentity);
        }
        // The native API uses uint32_t and reserves UINT32_MAX for EOF.
        if bytes.len() >= u32::MAX as usize {
            return Err(Error::FileTooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|err| Error::InvalidUtf8 {
            valid_up_to: err.valid_up_to(),
        })?;
        let (previous, mode) = match edit.map(|e| self.reuse(&version, text, e)) {
            None => (None, Mode::Full),
            Some(Err(reason)) => (None, reason),
            Some(Ok(tree)) => (Some(tree), Mode::Incremental),
        };
        self.parser.reset();
        let tree = self
            .parser
            .parse(bytes, previous.as_ref())
            .ok_or(Error::Interrupted)?;
        let diagnostics = diagnostics(&tree);
        Ok(Parsed {
            version,
            grammar: self.grammar.clone(),
            source: text.to_owned(),
            tree,
            diagnostics,
            mode,
        })
    }
}

// Walk using a cursor rather than recursion on untrusted nesting depths.
// Anonymous missing tokens can have zero length and must not be dropped.
fn diagnostics(tree: &Tree) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.is_missing() || node.is_error() {
            let reason = if node.is_missing() {
                "missing"
            } else {
                "error"
            };
            out.push(Diagnostic {
                span: node.byte_range(),
                message: format!("{reason}: {}", node.kind()),
            });
        }
        if node.has_error() && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A small real grammar exercises the engine boundary without importing
    // either candidate language into the production dependency graph.
    fn syntax(revision: &str) -> Syntax {
        let language: Language = tree_sitter_json::LANGUAGE.into();
        let abi = language.abi_version();
        Syntax::load(language, revision, abi).unwrap()
    }

    fn version(id: &str) -> Version {
        Version {
            file: b"target/a.json".to_vec(),
            revision: id.to_owned(),
        }
    }

    fn hint(previous: &Parsed, old: Range<usize>, new_end: usize) -> Edit<'_> {
        Edit {
            previous,
            expected_base: previous.version(),
            old,
            new_end,
        }
    }

    fn assert_same_tree(a: &Parsed, b: &Parsed) {
        assert_eq!(a.diagnostics(), b.diagnostics());
        let mut stack = vec![(a.tree().root_node(), b.tree().root_node())];
        while let Some((x, y)) = stack.pop() {
            assert_eq!(x.kind(), y.kind());
            assert_eq!(x.range(), y.range());
            assert_eq!(x.is_missing(), y.is_missing());
            assert_eq!(x.child_count(), y.child_count());
            for i in 0..x.child_count() {
                stack.push((x.child(i).unwrap(), y.child(i).unwrap()));
            }
        }
    }

    #[test]
    fn splice_sequence_matches_fresh_trees_and_preserves_previous_versions() {
        let mut parser = syntax("json");
        let prefix = "{\"蜜\":";
        let source = format!("{prefix}1}}");
        let first = parser.parse(version("a"), source.as_bytes(), None).unwrap();
        let next = format!("{prefix}\r\n[2,3]}}");
        let start = prefix.len();
        let replacement_end = next.len() - 1;
        let edit = hint(&first, start..start + 1, replacement_end);
        let coordinates = edit.prepare(&next).unwrap();
        assert_eq!(
            coordinates.start_position,
            Point {
                row: 0,
                column: start
            }
        );
        assert_eq!(coordinates.new_end_position, Point { row: 1, column: 5 });
        let second = parser
            .parse(version("b"), next.as_bytes(), Some(edit))
            .unwrap();
        assert_eq!(second.mode(), Mode::Incremental);
        let mut clean = syntax("json");
        assert_same_tree(
            &second,
            &clean.parse(version("b"), next.as_bytes(), None).unwrap(),
        );
        let third = parser
            .parse(
                version("c"),
                source.as_bytes(),
                Some(hint(&second, start..replacement_end, start + 1)),
            )
            .unwrap();
        assert_eq!(third.mode(), Mode::Incremental);
        assert_same_tree(
            &third,
            &clean.parse(version("c"), source.as_bytes(), None).unwrap(),
        );
        assert_same_tree(&first, &third);
        assert!(third.diagnostics().is_empty());
    }

    #[test]
    fn stale_offsets_file_version_or_grammar_force_rebuild() {
        let mut parser = syntax("json");
        let first = parser.parse(version("a"), b"[1]", None).unwrap();
        let fresh = parser.parse(version("b"), b"[2]", None).unwrap();
        let stale = version("unrelated");
        let mut moved = version("b");
        moved.file = b"target/b.json".to_vec();
        for (id, edit, mode) in [
            (version("b"), hint(&first, 0..1, 1), Mode::RebuiltOffsets),
            (
                version("b"),
                hint(&first, 1..usize::MAX, 2),
                Mode::RebuiltOffsets,
            ),
            (
                version("b"),
                Edit {
                    expected_base: &stale,
                    ..hint(&first, 1..2, 2)
                },
                Mode::RebuiltVersion,
            ),
            (moved, hint(&first, 1..2, 2), Mode::RebuiltVersion),
        ] {
            let result = parser.parse(id, b"[2]", Some(edit)).unwrap();
            assert_eq!(result.mode(), mode);
            assert_same_tree(&result, &fresh);
        }
        let result = syntax("next")
            .parse(version("b"), b"[2]", Some(hint(&first, 1..2, 2)))
            .unwrap();
        assert_eq!(result.mode(), Mode::RebuiltGrammar);
        assert_same_tree(&result, &fresh);
    }

    #[test]
    fn bad_abi_invalid_utf8_and_incomplete_syntax_are_distinct() {
        let language: Language = tree_sitter_json::LANGUAGE.into();
        assert!(matches!(
            Syntax::load(language, "json", 0),
            Err(Error::Abi { expected: 0, .. })
        ));
        let mut parser = syntax("json");
        assert!(matches!(
            parser.parse(version("x"), b"[\xff]", None),
            Err(Error::InvalidUtf8 { valid_up_to: 1 })
        ));
        for bytes in [b"{\"id\":1".as_slice(), b"[1, @, 2]"] {
            let result = parser.parse(version("broken"), bytes, None).unwrap();
            assert!(result.tree().root_node().has_error());
            assert!(!result.diagnostics().is_empty());
            for issue in result.diagnostics() {
                assert!(bytes.get(issue.span.clone()).is_some());
            }
        }
    }
}
