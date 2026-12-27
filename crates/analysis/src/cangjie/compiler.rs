//! Import only pinned reports from a trusted Cangjie compiler bridge.
use crate::{
    compiler::{Archive, Error, Invocation, ingest},
    contract::Language,
};

pub fn import(call: &Invocation, source: &str, raw: &[u8]) -> Result<Archive, Error> {
    ingest(Language::Cangjie, call, source, raw)
}

/// Create the request from a locked workspace before accepting any report.
pub fn request<'s>(
    input:&crate::contract::Input<'s>,
    manifest:&crate::workspace::manifest::Manifest,
)->Result<crate::compiler::bridge::Request<'s>,crate::compiler::bridge::Error>{
    crate::compiler::bridge::request(Language::Cangjie,input,manifest)
}
