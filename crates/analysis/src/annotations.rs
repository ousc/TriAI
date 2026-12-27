//! Ownership stays separate: the parser attests attachment, the document
//! adapter publishes its excerpt and the configured protocol supplies roles.
use crate::{contract::Report, runtime};
use std::{collections::BTreeSet, ops::Range};
use triai_core::package::{Nat, Row};
#[derive(Clone, Debug)]
pub enum Kind {
    Comment,
    Attribute(Nat),
}
#[derive(Clone, Debug)]
pub struct Attachment {
    pub declaration: Nat,
    pub fragment: Nat,
    pub span: Range<usize>,
    pub kind: Kind,
}
#[derive(Default, Debug)]
pub struct Anchors {
    pub language: Report,
    pub documents: Report,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Span,
    Duplicate,
    WrongBuild,
    MissingAttribute,
    InvalidConfig,
}

#[derive(serde::Deserialize)]
#[serde(rename_all="snake_case",deny_unknown_fields)]
enum Observation{
    Comment{fragment:Nat,declaration:Range<usize>},
    Attribute{fragment:Nat,declaration:Range<usize>,attribute:Nat},
}

/// The bridge reports explicit attachment to a declaration span. Resolve
/// only through the pinned host symbol map. No nearest-name fallback.
pub fn from_export(
    archive:&crate::compiler::Archive,source:&str,sidecar:&[u8],document:&Nat,
    mut declaration_id:impl FnMut(&Range<usize>)->Option<Nat>,
)->Result<Anchors,crate::projection::Error>{
    use crate::projection::{self,Error as Invalid};
    let records=projection::read::<Observation>(archive.language,archive,source,sidecar)?;
    let symbols:BTreeSet<_>=archive.report.symbols.iter().map(|s|(s.span.start,s.span.end)).collect();
    let mut result=Anchors::default();
    let mut attachments=Vec::new();
    let mut seen=BTreeSet::new();
    for record in records{
        let (fragment,declaration,kind)=match record.event{
            Observation::Comment{fragment,declaration}=>(fragment,declaration,Kind::Comment),
            Observation::Attribute{fragment,declaration,attribute}=>(fragment,declaration,Kind::Attribute(attribute)),
        };
        if !seen.insert((record.span.start,record.span.end)) || record.span.is_empty()
            || source.get(declaration.clone()).is_none_or(str::is_empty){
            return Err(Invalid::InvalidSpan)
        }
        let excerpt=source[record.span.clone()].trim_start();
        if match &kind{
            Kind::Attribute(_)=>!excerpt.starts_with('@'),
            Kind::Comment=>!(excerpt.starts_with("//") || excerpt.starts_with("/*")),
        }{
            return Err(Invalid::Inconsistent);
        }
        let target=if symbols.contains(&(declaration.start,declaration.end)){
            declaration_id(&declaration)
        }else{None};
        let Some(declaration)=target else{
            projection::gap(&mut result.language,&record.span,"unresolved declaration attachment");
            continue;
        };
        attachments.push(Attachment{declaration,fragment,span:record.span,kind});
    }
    let mut anchors=project(source,document,&attachments).map_err(|_|Invalid::Inconsistent)?;
    anchors.language.diagnostics=archive.gaps.clone();
    anchors.language.diagnostics.extend(result.language.diagnostics);
    Ok(anchors)
}

pub fn project(source: &str, document: &Nat, attachments: &[Attachment]) -> Result<Anchors, Error> {
    let mut result = Anchors::default();
    let mut fragments = BTreeSet::new();
    let mut attributes = BTreeSet::new();
    for a in attachments {
        if source
            .get(a.span.clone())
            .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Span);
        }
        if !fragments.insert(&a.fragment) {
            return Err(Error::Duplicate);
        }
        let role = match &a.kind {
            Kind::Comment => 0,
            Kind::Attribute(id) => {
                if !attributes.insert(id) {
                    return Err(Error::Duplicate);
                }
                result.language.facts.push((
                    ("annotation".into(), vec![a.declaration.clone(), id.clone()]),
                    a.span.clone(),
                ));
                1
            }
        };
        result.documents.facts.push((
            (
                "rangeAtDoc".into(),
                vec![a.fragment.clone(), document.clone()],
            ),
            a.span.clone(),
        ));
        result.documents.facts.push((
            (
                "annotates".into(),
                vec![a.fragment.clone(), a.declaration.clone(), role.into()],
            ),
            a.span.clone(),
        ));
    }
    Ok(result)
}
impl Anchors {
    pub fn protocol<'a>(
        &self,
        build: &Nat,
        binding: &'a runtime::Binding,
    ) -> Result<&'a [Row], Error> {
        if build != &binding.build {
            return Err(Error::WrongBuild);
        }
        if !self
            .language
            .facts
            .iter()
            .any(|(row, _)| row == &binding.annotation)
        {
            return Err(Error::MissingAttribute);
        }
        Ok(&binding.protocol)
    }
}

/// Input is an authenticated configuration, not source order. Empty slots
/// preserve the record boundary without inventing an ordinal.
pub fn fields(build: &Nat, config: &runtime::Report) -> Result<Vec<Row>, Error> {
    if build != &config.header().build {
        return Err(Error::WrongBuild);
    }
    let rows = runtime::fields::project(config).map_err(|_| Error::InvalidConfig)?;
    let mut slots = BTreeSet::new();
    for (n, v) in &rows {
        match n.as_str() {
            "fieldSlot" if slots.insert((&v[0], &v[1])) => {}
            "recordBody" => {}
            _ => return Err(Error::InvalidConfig),
        }
    }
    Ok(rows)
}

#[cfg(test)]
pub(crate) fn test_declaration(data: serde_json::Value) -> runtime::Report {
    let raw = serde_json::to_vec(&data).unwrap();
    let header = serde_json::json!({"producer":"test","version":"1","build":0,"deployment":0,"kind":"declaration","lo":0,"hi":raw.len()});
    runtime::Report::decode(&serde_json::to_vec(&header).unwrap(), raw.into()).unwrap()
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn repeated_names_do_not_override_attachments() {
        let anchors = project(
            "// tag\n@tag",
            &0.into(),
            &[
                Attachment {
                    fragment: 0.into(),
                    declaration: 0.into(),
                    span: 0..6,
                    kind: Kind::Comment,
                },
                Attachment {
                    fragment: 1.into(),
                    declaration: 1.into(),
                    span: 7..11,
                    kind: Kind::Attribute(1.into()),
                },
            ],
        )
        .unwrap();
        let mut rows: Vec<_> = anchors
            .documents
            .facts
            .iter()
            .chain(&anchors.language.facts)
            .map(|(r, _)| r.clone())
            .collect();
        let message = json!({"channel":1,"code":1,"interface":1,"version":1});
        let binding = runtime::ipc::project(&test_declaration(json!({
            "binding":{"instance":0,"endpoint":1,"attribute":1,"operation":0,"direction":"send"},
            "channel_spec":message,"endpoint_spec":message
        })))
        .unwrap();
        rows.extend_from_slice(anchors.protocol(&0.into(), &binding).unwrap());
        let config = test_declaration(
            json!({"records":[{"protocol":1,"group":0,"slots":[[2,1]]}],"sends":[],"mappings":[],"reads":[]}),
        );
        rows.extend(fields(&0.into(), &config).unwrap());
        let plan = triai_core::plan::Plan::embedded().unwrap();
        let ids: Vec<_> = (0..=2).map(Nat::from).collect();
        let e = triai_core::interpreter::Evaluator::new(&plan, &ids, &rows, 200_000).unwrap();
        for (name, args, want) in [
            ("R29", vec![1, 0, 0], true),
            ("R29", vec![0, 0, 0], false),
            ("R30", vec![1, 1, 2], true),
            ("R30", vec![1, 1, 0], false),
            ("R36", vec![1, 1], true),
            ("R36", vec![1, 0], false),
        ] {
            assert_eq!(
                e.member(name, &args.into_iter().map(Nat::from).collect::<Vec<_>>()),
                Ok(want)
            );
        }
    }
}
