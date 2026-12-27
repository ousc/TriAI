//! Resolve Markdown against a frozen release. A virtual example owns its own
//! language input. Only R18 can dispatch its call sites to implementations.
use crate::contract::{Analyzer, Checked, Input, Language};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{collections::BTreeSet, ops::Range};
use triai_core::package::{Error, Nat, ObjectId, Package, Source};

/// Host allocation for a particular occurrence in the referring revision.
/// For a cross-document link the qualified token belongs to the source
/// document and is distinct from any local title or other revision's token.
pub struct Binding {
    pub reference: Nat,
    pub code_bound: bool,
    pub anchor: Option<Anchor>,
}

pub struct Anchor {
    pub document: Nat,
    pub token: Nat,
    pub qualified: Nat,
}

pub struct Environment<'a> {
    pub template: Input<'a>,
    pub adapter: &'a dyn Analyzer,
}

pub struct Example {
    pub bytes: Vec<u8>,
    pub checked: Checked,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Link(Range<usize>),
    Ambiguous(Nat),
    Language(Range<usize>),
    IncompleteExample(Range<usize>),
}

#[derive(Default)]
pub struct Report {
    pub sources: Vec<Source>,
    pub unresolved: Vec<Missing>,
    pub examples: Vec<Example>,
}

/// Coverage is only a candidate for the authorized certificate issuer. The
/// issuer also checks full revision coverage and all language dependencies.
pub struct FragmentInput<'a> {
    pub package: &'a Package,
    pub snapshot: &'a Nat,
    pub document: &'a Nat,
    pub fragment: &'a Nat,
    pub object: &'a ObjectId,
    pub span: Range<usize>,
    pub producer: &'a str,
}

impl FragmentInput<'_> {
    /// Only the independent issuer can bind a certificate to the snapshot,
    /// input bytes, parser version, all linked revisions and dispatch coverage.
    /// The extraction report alone never establishes completeDocRefs.
    pub fn coverage(
        &self,
        report: &Report,
        certificate: &ObjectId,
        verify: impl FnOnce(&Self, &Report, &[u8]) -> bool,
    ) -> Result<Source, Error> {
        if !report.unresolved.is_empty() || certificate == self.object {
            return Err(Error::BadSource);
        }
        let (_, bytes) = self
            .package
            .objects
            .iter()
            .find(|(id, _)| id == certificate)
            .ok_or(Error::BadSource)?;
        if bytes.is_empty() || !verify(self, report, bytes) {
            return Err(Error::BadSource);
        }
        Ok((
            (
                "completeDocRefs".into(),
                vec![self.snapshot.clone(), self.fragment.clone()],
            ),
            certificate.clone(),
            0.into(),
            Nat::from(bytes.len() as u64),
            self.producer.into(),
        ))
    }

    fn emit(&self, out: &mut Report, name: &str, args: Vec<Nat>, span: &Range<usize>) {
        out.sources.push((
            (name.into(), args),
            self.object.clone(),
            Nat::from(span.start as u64),
            Nat::from(span.end as u64),
            self.producer.into(),
        ));
    }

    /// The host resolves paths only within the pinned document set. Returning
    /// None for an unknown link never falls back to another release.
    pub fn extract(
        &self,
        mut bind: impl FnMut(&str, Range<usize>) -> Option<Binding>,
        environment: Option<&Environment<'_>>,
    ) -> Result<Report, Error> {
        let row = (
            "rangeAtDoc".to_string(),
            vec![self.fragment.clone(), self.document.clone()],
        );
        if self.producer.trim().is_empty()
            || !self.package.rows.contains(&row)
            || !self.package.sources.iter().any(|(r, id, lo, hi, _)| {
                *r == row
                    && id == self.object
                    && *lo == Nat::from(self.span.start as u64)
                    && *hi == Nat::from(self.span.end as u64)
            })
        {
            return Err(Error::BadSource);
        }
        let bytes = &self
            .package
            .objects
            .iter()
            .find(|(id, _)| id == self.object)
            .ok_or(Error::BadSource)?
            .1;
        let text = std::str::from_utf8(bytes).map_err(|_| Error::BadSource)?;
        if text.get(self.span.clone()).is_none_or(str::is_empty) {
            return Err(Error::BadSource);
        }
        let mut out = Report::default();
        let mut code = None::<(String, Vec<u8>)>;
        for (event, span) in
            Parser::new_ext(text, Options::ENABLE_HEADING_ATTRIBUTES).into_offset_iter()
        {
            if span.start < self.span.start || span.end > self.span.end {
                continue;
            }
            match event {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    let Some(binding) = bind(&dest_url, span.clone()) else {
                        out.unresolved.push(Missing::Link(span));
                        continue;
                    };
                    self.emit(
                        &mut out,
                        "textRef",
                        vec![self.fragment.clone(), binding.reference.clone()],
                        &span,
                    );
                    let Some(anchor) = binding.anchor else {
                        if !binding.code_bound {
                            out.unresolved.push(Missing::Link(span));
                        }
                        continue;
                    };
                    let cross = anchor.document != *self.document;
                    if cross == (anchor.token == anchor.qualified) {
                        return Err(Error::BadPackage);
                    }
                    let targets: BTreeSet<_> = self
                        .package
                        .rows
                        .iter()
                        .filter_map(|(name, args)| match args.as_slice() {
                            [doc, token, target]
                                if name == "sectionAnchor"
                                    && *doc == anchor.document
                                    && *token == anchor.token =>
                            {
                                Some(target.clone())
                            }
                            _ => None,
                        })
                        .collect();
                    self.emit(
                        &mut out,
                        "linkToken",
                        vec![binding.reference.clone(), anchor.qualified.clone()],
                        &span,
                    );
                    if cross {
                        for target in &targets {
                            self.emit(
                                &mut out,
                                "sectionAnchor",
                                vec![
                                    self.document.clone(),
                                    anchor.qualified.clone(),
                                    target.clone(),
                                ],
                                &span,
                            );
                        }
                    }
                    if !binding.code_bound {
                        match targets.len() {
                            0 => out.unresolved.push(Missing::Link(span)),
                            1 => (),
                            _ => out.unresolved.push(Missing::Ambiguous(binding.reference)),
                        }
                    }
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("").to_lowercase()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((language, Vec::new()));
                }
                Event::Text(value) => {
                    if let Some((_, buf)) = code.as_mut() {
                        buf.extend_from_slice(value.as_bytes());
                    }
                }
                Event::End(TagEnd::CodeBlock) => {
                    let (language, body) = code.take().ok_or(Error::BadSource)?;
                    let Some(env) = environment.filter(|env| {
                        matches!(
                            (env.template.language, language.as_str()),
                            (Language::Cangjie, "cj" | "cangjie")
                                | (Language::ArkTs, "ets" | "arkts")
                        )
                    }) else {
                        out.unresolved.push(Missing::Language(span));
                        continue;
                    };
                    let template = &env.template;
                    let ext = match template.language {
                        Language::Cangjie => "cj",
                        Language::ArkTs => "ets",
                    };
                    let path = format!(
                        "examples/{}/{}/{}.{}",
                        self.document, self.fragment, span.start, ext
                    );
                    let checked = Input {
                        workspace: template.workspace,
                        slot: template.slot,
                        target: template.target,
                        language: template.language,
                        path: path.as_bytes(),
                        bytes: &body,
                        producer: template.producer,
                        version: template.version,
                    }
                    .run(env.adapter)
                    .map_err(|_| Error::BadSource)?;
                    let report = checked.report();
                    if !report.diagnostics.is_empty() || !report.covered.contains(&(0..body.len()))
                    {
                        out.unresolved
                            .push(Missing::IncompleteExample(span.clone()));
                    }
                    for ((name, args), _) in &report.facts {
                        if name == "tokenRole" && args[1] == Nat::from(3) {
                            self.emit(
                                &mut out,
                                "exampleSite",
                                vec![self.fragment.clone(), args[0].clone()],
                                &span,
                            );
                        }
                    }
                    out.examples.push(Example {
                        bytes: body,
                        checked,
                    });
                }
                _ => (),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{contract, documents::Revision};
    use triai_core::{
        package::History,
        workspace::{Inputs, Mount, Selection},
    };

    fn fixture(text: &str) -> Package {
        Revision {
            document: "guide",
            revision: "v",
            producer: "md/1",
            original: text.as_bytes(),
        }
        .markdown(&History::default(), "r")
        .unwrap()
    }
    fn input(p: &Package) -> FragmentInput<'_> {
        let row = p.rows.iter().find(|r| r.0 == "rangeAtDoc").unwrap();
        let src = p.sources.iter().find(|s| s.0 == *row).unwrap();
        static SNAP: std::sync::LazyLock<Nat> = std::sync::LazyLock::new(|| 0.into());
        FragmentInput {
            package: p,
            snapshot: &SNAP,
            document: &row.1[1],
            fragment: &row.1[0],
            object: &src.1,
            span: usize::try_from(&src.2.0).unwrap()..usize::try_from(&src.3.0).unwrap(),
            producer: "links/1",
        }
    }
    #[test]
    fn qualified_link_preserves_both_targets_and_blocks_coverage() {
        let mut p = fixture("[open](other.md#Open)");
        let cert = ObjectId::Name("coverage".into());
        p.objects.push((cert.clone(), b"proof".to_vec()));
        for target in [3u64, 4] {
            p.rows.push((
                "sectionAnchor".into(),
                vec![1.into(), 2.into(), target.into()],
            ));
        }
        let report = input(&p)
            .extract(
                |url, _| {
                    assert_eq!(url, "other.md#Open");
                    Some(Binding {
                        reference: 5.into(),
                        code_bound: false,
                        anchor: Some(Anchor {
                            document: 1.into(),
                            token: 2.into(),
                            qualified: 6.into(),
                        }),
                    })
                },
                None,
            )
            .unwrap();
        assert_eq!(report.unresolved, vec![Missing::Ambiguous(5.into())]);
        assert_eq!(
            input(&p).coverage(&report, &cert, |_, _, _| true),
            Err(Error::BadSource)
        );
        assert_eq!(
            report
                .sources
                .iter()
                .filter(|s| s.0.0 == "sectionAnchor")
                .count(),
            2
        );
        assert!(!report.sources.iter().any(|s| s.0.0 == "completeDocRefs"));
    }

    struct Adapter;
    impl Analyzer for Adapter {
        fn analyze(&self, i: &Input<'_>) -> contract::Report {
            assert_eq!(i.bytes, b"open()\n");
            assert!(i.path.starts_with(b"examples/"));
            contract::Report {
                facts: vec![(("tokenRole".into(), vec![3.into(), 3.into()]), 0..6)],
                covered: std::iter::once(0..i.bytes.len()).collect(),
                diagnostics: vec![],
            }
        }
    }
    #[test]
    fn virtual_sample_requires_language_environment_and_does_not_imply_dispatch() {
        let mut p = fixture("```cj\nopen()\n```\n");
        let cert = ObjectId::Name("coverage".into());
        p.objects.push((cert.clone(), b"proof".to_vec()));
        let absent = input(&p).extract(|_, _| None, None).unwrap();
        assert!(matches!(
            absent.unresolved.as_slice(),
            [Missing::Language(_)]
        ));
        assert!(absent.sources.is_empty());
        assert_eq!(
            input(&p).coverage(&absent, &cert, |_, _, _| true),
            Err(Error::BadSource)
        );
        let w = Inputs {
            workspace: "docs".into(),
            root: Mount {
                repository: "lib".into(),
                selection: Selection::Branch("main".into()),
            },
            dependencies: Default::default(),
            configuration: b"debug".to_vec(),
            producer: "source/1".into(),
            coverage: b"docs".to_vec(),
        }
        .resolve(|_| {
            Some(triai_core::workspace::Revision {
                commit: "a".repeat(40),
                tree: "b".repeat(40),
                parents: vec![],
                changes: Default::default(),
            })
        })
        .unwrap();
        let env = Environment {
            template: Input {
                workspace: &w,
                slot: None,
                target: "debug",
                language: Language::Cangjie,
                path: b"guide.md",
                bytes: &[],
                producer: "adapter",
                version: "1",
            },
            adapter: &Adapter,
        };
        let report = input(&p).extract(|_, _| None, Some(&env)).unwrap();
        assert!(report.unresolved.is_empty());
        assert_eq!(report.examples.len(), 1);
        assert_eq!(report.sources.len(), 1);
        assert_eq!(report.sources[0].0.0, "exampleSite");
        assert_eq!(report.sources[0].0.1[1], Nat::from(3));
        assert_eq!(
            input(&p).coverage(&report, &cert, |_, _, _| false),
            Err(Error::BadSource)
        );
        let covered = input(&p)
            .coverage(&report, &cert, |ctx, _, raw| {
                *ctx.snapshot == Nat::from(0) && raw == b"proof"
            })
            .unwrap();
        assert_eq!(covered.0.0, "completeDocRefs");
    }
}
