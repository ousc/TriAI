//! Feed the same guide proposal generator used by the approved joint reviewer.
//! Keep the complete revision-bound proposal for replay, never infer a verdict.
use super::*;
use crate::production::source_inventory::joint::{Endpoint, GUIDE_RULE, GuideIndex, guide_source};

pub(super) fn discover(input: &Path) -> io::Result<Vec<serde_json::Value>> {
    let mut index = GuideIndex::default();
    let mut src = fs::File::open(input.join("inputs.bin"))?;
    let mut bytes = vec![];
    for docs in [true, false] {
        let catalog = BufReader::new(fs::File::open(input.join("catalog.jsonl"))?);
        for line in catalog.lines() {
            let row: Row = serde_json::from_str(&line?)?;
            let f = row.file;
            let eligible = if docs {
                matches!(
                    f.path.rsplit('.').next(),
                    Some("md" | "markdown" | "mdx" | "mdown")
                )
            } else {
                guide_source(&f.path)
            };
            if !eligible {
                continue;
            }
            let (Some(offset), Some(size), Some(hash)) = (row.offset, row.size, row.hash) else {
                continue;
            };
            if size > 64 * 1024 * 1024 {
                continue;
            }
            src.seek(io::SeekFrom::Start(offset))?;
            bytes.resize(size, 0);
            src.read_exact(&mut bytes)?;
            if sha(&bytes) != hash {
                return Err(invalid("guide input hash"));
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            let e = Endpoint {
                slot: Some(f.repo),
                tree: f.commit,
                path: f.path,
                blob: hash,
                start: 1,
                end: 1,
            };
            if docs {
                index.observe_doc(&e, text)
            } else {
                index.observe_source(&e, text)
            }
        }
    }
    Ok(index.finish().into_iter().map(|(p,doc,source)|{
        json!({"source":p.from.slot,"sourceCommit":p.from.tree,"from":p.from.path,"line":p.from.start,"sourceLastLine":p.from.end,"text":doc,
            "target":p.to.slot,"targetCommit":p.to.tree,"to":p.to.path,"endLine":p.to.end,"targetText":source,
            "kind":"doccode","resource":p.kind,"status":"candidate","count":1,"rule":GUIDE_RULE,"proposal":p})
    }).collect())
}
