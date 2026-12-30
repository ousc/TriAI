//! S14 inspection projection. Candidate records never assert a public fact.
use serde::{Deserialize, Serialize};
pub mod concepts;
pub mod pairing;
pub mod points;
pub mod proposals;
pub mod prose;
pub mod slice;

macro_rules! record {
 ($name:ident {$($key:ident : $ty:ty),* $(,)?}) => {
 #[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
 pub struct $name { $(pub $key:$ty,)* }
 }
}
record!(File {
    repo: String,
    commit: String,
    path: String,
    config: String
});
record!(Span {
    start: usize,
    end: usize,
    line: usize,
    text: String
});
record!(Role {
    kind: String,
    span: Span,
    owner: String,
    unit: String
});
record!(Duty {span:Span,subject:String,action:String,op:String,stage:String,modality:String,outcome:String,roles:Vec<Role>,conditions:Vec<Span>,exceptions:Vec<Span>,terms:Vec<String>,unknown:Vec<String>});
record!(Point {decl:Span,guard:Span,effect:Span,truth:bool,op:String,operands:Vec<Role>,outcome:String,stage:String,controls:Vec<Span>,terms:Vec<String>,unknown:Vec<String>});
record!(Call {
    id: String,
    site: Span,
    callee: File,
    definition: Span,
    confirmed: bool
});
record!(Slice {sources:Vec<Role>,controls:Vec<Span>,calls:Vec<Call>,unknown:Vec<String>,states:usize});
record!(Pair {rank:usize,score:i64,channels:Vec<String>,mapping:Vec<(usize,usize)>,status:String,reasons:Vec<String>,gaps:Vec<String>,counter:Vec<String>,attempts:usize});
pub fn span(text: &str, start: usize, end: usize) -> Span {
    Span {
        start,
        end,
        line: 1 + text.as_bytes()[..start]
            .iter()
            .filter(|&&c| c == 10)
            .count(),
        text: text[start..end].into(),
    }
}
pub mod engine;
mod location;
pub mod query;
mod retrieval;
pub mod verify;
