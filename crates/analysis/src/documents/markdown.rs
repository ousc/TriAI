//! Only the archived UTF-8 bytes may supply offsets. Markdown rendering,
//! entity decoding and heading text are never used to reconstruct a quote.
use super::{Fragment, Kind, Revision};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use triai_core::package::{Error, History, Package};

/// Heading attributes supply explicit IDs. Otherwise the visible heading text
/// is the exact lookup token. Equal tokens must remain ambiguous for R56.
pub fn fragments(original: &[u8]) -> Result<Vec<Fragment>, Error> {
    let text = std::str::from_utf8(original).map_err(|_| Error::BadSource)?;
    let mut result: Vec<Fragment> = Vec::new();
    let mut title = None::<String>;
    for (event, bytes) in
        Parser::new_ext(text, Options::ENABLE_HEADING_ATTRIBUTES).into_offset_iter()
    {
        let kind = match event {
            Event::Start(Tag::Heading { id, .. }) => {
                let anchor = id.map(|s| s.to_string());
                if anchor.is_none() {
                    title = Some(String::new());
                }
                result.push(Fragment {
                    kind: Kind::Heading,
                    bytes,
                    anchor,
                });
                continue;
            }
            Event::Text(value) | Event::Code(value) => {
                if let Some(buffer) = title.as_mut() {
                    buffer.push_str(&value);
                }
                continue;
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(buffer) = title.as_mut() {
                    buffer.push(' ');
                }
                continue;
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(buffer) = title.take() {
                    let label = buffer.trim();
                    if !label.is_empty() {
                        result.last_mut().ok_or(Error::BadSource)?.anchor = Some(label.into());
                    }
                }
                continue;
            }
            Event::Start(Tag::Paragraph) => Kind::Paragraph,
            Event::Start(Tag::CodeBlock(_)) => Kind::Code,
            Event::Start(Tag::BlockQuote(_)) => Kind::Quote,
            _ => continue,
        };
        result.push(Fragment {
            kind,
            bytes,
            anchor: None,
        });
    }
    Ok(result)
}

impl Revision<'_> {
    pub fn markdown(&self, history: &History, release: &str) -> Result<Package, Error> {
        self.project(history, release, &fragments(self.original)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use triai_core::package::ObjectId;

    #[test]
    fn nested_fence_and_duplicate_chinese_headings_keep_original_bytes() {
        let input = concat!(
            "# **说明**\r\n\r\n",
            "甲 &amp; 乙\r\n\r\n",
            "> 引文\r\n>\r\n> ````rust\r\n> ```\r\n> 中文\r\n> ````\r\n\r\n",
            "## 说明\r\n",
        );
        let source = Revision {
            document: "guide.md",
            revision: "a",
            producer: "markdown/1",
            original: input.as_bytes(),
        };
        let parts = fragments(source.original).unwrap();
        let snippet = |kind| {
            let part = parts.iter().find(|f| f.kind == kind).unwrap();
            &input[part.bytes.clone()]
        };
        assert!(snippet(Kind::Paragraph).starts_with("甲 &amp; 乙"));
        assert!(snippet(Kind::Quote).starts_with("> 引文"));
        assert!(snippet(Kind::Code).contains("````rust\r\n> ```\r\n> 中文"));
        let package = source.markdown(&History::default(), "r").unwrap();
        Package::parse(&serde_json::to_vec(&package).unwrap()).unwrap();
        let digest = ObjectId::Name(format!("{:x}", Sha256::digest(input.as_bytes())));
        assert_eq!(
            package.objects,
            vec![(digest.clone(), input.as_bytes().to_vec())]
        );
        let anchors: Vec<_> = package
            .rows
            .iter()
            .filter(|r| r.0 == "sectionAnchor")
            .collect();
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].1[..2], anchors[1].1[..2]);
        assert_ne!(anchors[0].1[2], anchors[1].1[2]);
        let mut slices = Vec::new();
        for ((name, _), object, lo, hi, producer) in &package.sources {
            assert_eq!(*object, digest);
            assert_eq!(producer, "markdown/1");
            if name == "rangeAtDoc" {
                let span = usize::try_from(&lo.0).unwrap()..usize::try_from(&hi.0).unwrap();
                slices.push(&package.objects[0].1[span]);
            }
        }
        let mut expected: Vec<_> = parts
            .iter()
            .map(|p| &source.original[p.bytes.clone()])
            .collect();
        slices.sort();
        expected.sort();
        assert_eq!(slices, expected);
    }

    #[test]
    fn heading_identity_is_distinct_from_literal_source() {
        let parts = fragments(b"# Friendly {#stable}\n\nA `name`\n===\n").unwrap();
        assert_eq!(parts[0].anchor.as_deref(), Some("stable"));
        assert_eq!(parts[1].anchor.as_deref(), Some("A name"));
        assert_eq!(fragments(&[0xff, 0xfe, 0x23, 0]), Err(Error::BadSource));
    }
}
