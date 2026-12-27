//! A deliberately closed ArkTS import. The root is mounted next to the
//! dependency at slot api, whose entry point is api.ets.
use super::*;
pub(super) const APP:&[u8]=b"import { lookup } from './api'\n\nexport function resolve(id: number): number {\n  return lookup(id);\n}\n";
pub(super) const LIB:&[u8]=b"export function lookup(id: number): number {\n  return id;\n}\n";

#[path="cross/language.rs"]
mod language;
#[path="cross/cert.rs"]
mod cert;
#[path="cross/archive.rs"]
mod archive;
#[path="cross/relations.rs"]
mod relations;

pub(super) fn add_semantics(captures:&mut Vec<publish::Capture>, target:&Key) {
    fn syntax<'a>(captures:&'a [publish::Capture],body:&[u8])->&'a [Fact] {
        let mut inputs=captures.iter().filter(|c| c.bytes.as_slice()==body && c.facts.iter().any(|f|f.name=="rangeAt"));
        let input=inputs.next().expect("missing grammar observations");
        assert!(inputs.next().is_none());
        input.facts.as_slice()
    }
    let (caller,dependency)=language::semantics(syntax(captures,APP),syntax(captures,LIB),target);
    for (body,facts) in [(APP,caller),(LIB,dependency)]{
        captures.push(publish::Capture{
            object:key("blob",&digest(body)),bytes:body.to_vec(),
            producer:"import-body".into(),version:"1".into(),facts,
        });
    }
}

pub(super) fn certify(p:&Package)->publish::Capture{
    relations::verify(p,false);
    let row=cert::certify(p).expect("closed two-module import");
    cert::check_rejections(p);
    publish::Capture{
        object:key("blob",&digest(APP)),bytes:APP.to_vec(),
        producer:"import-scope".into(),version:"1".into(),facts:vec![row],
    }
}

pub(super) fn resolved(p:&Package){
    relations::verify(p,true);
}

pub(super) fn replay(pin:&triai_store::catalog::snapshot::Snapshot,grant:&triai_core::session::Grant){
    archive::verify(pin,grant);
}
