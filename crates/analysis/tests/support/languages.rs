//! Import by path from the isolated runner after checking the two grammar locks.
//! The runner supplies each real grammar as tree_sitter::Language.

use std::ops::Range;
use tree_sitter::Language;
use triai_analysis::{
    arkts, cangjie,
    nodes::{Extraction, Kind},
    syntax::{Edit, Error, Mode, Parsed, Syntax, Version},
};

struct Fixture {
    file: &'static str,
    before: &'static [u8],
    after: &'static [u8],
    // Declaration, caller, reference, call. Mirrors fixtures/languages/ranges.json.
    original: [Range<usize>; 4],
    renamed: [Range<usize>; 4],
}

fn assert_ranges(bytes: &[u8], out: &Extraction, expected: &[Range<usize>;4]) {
    assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    assert_eq!(out.declarations.len(), 2, "{out:?}");
    assert_eq!(out.calls.len(), 1, "{out:?}");
    let site=&out.calls[0];
    assert_eq!(out.declarations[0].name,expected[0]);
    assert_eq!(out.declarations[1].name,expected[1]);
    assert_eq!(site.reference,expected[2]);
    assert_eq!(site.full,expected[3]);
    assert_eq!(site.enclosing.as_ref(),Some(&out.declarations[1].full));
    assert_eq!(site.arguments.len(),1);
    assert_eq!(&bytes[site.arguments[0].clone()],b"id");
    assert_eq!(&bytes[site.reference.clone()],&bytes[out.declarations[0].name.clone()]);
}

fn check_edits(
    parser:&mut Syntax,
    fixture:Fixture,
    extract:fn(&Parsed)->Result<Extraction,Error>,
){
    let version=|id:&str|Version{file:fixture.file.as_bytes().to_vec(),revision:id.to_owned()};
    let initial=parser.parse(version("before"),fixture.before,None).unwrap();
    assert_ranges(fixture.before,&extract(&initial).unwrap(),&fixture.original);
    let mut current=initial;
    let mut buffer=fixture.before.to_vec();
    for (index,label) in [(2,"call-edited"),(0,"after")]{
        let old=fixture.original[index].clone();
        let replacement=&fixture.after[fixture.renamed[index].clone()];
        let new_end=old.start+replacement.len();
        buffer.splice(old.clone(),replacement.iter().copied());
        let edit=Edit{previous:&current,expected_base:current.version(),old,new_end};
        let updated=parser.parse(version(label),&buffer,Some(edit)).unwrap();
        assert_eq!(updated.mode(),Mode::Incremental);
        let full=parser.parse(version(label),&buffer,None).unwrap();
        assert_eq!(updated.tree().root_node().to_sexp(),full.tree().root_node().to_sexp());
        assert_eq!(extract(&updated).unwrap(),extract(&full).unwrap());
        current=updated;
    }
    assert_eq!(buffer,fixture.after);
    assert_ranges(fixture.after,&extract(&current).unwrap(),&fixture.renamed);
}

fn parse(parser:&mut Syntax,text:&str)->Parsed{
    let version=Version{file:b"extra".to_vec(),revision:text.to_owned()};
    parser.parse(version,text.as_bytes(),None).unwrap()
}

fn check_members(out:&Extraction,text:&str){
    assert!(out.diagnostics.is_empty(),"{out:?}");
    assert!(out.declarations.iter().any(|d|d.kind==Kind::Method && &text[d.name.clone()]=="read"));
    assert!(out.members.iter().any(|m|&text[m.property.clone()]=="lookup"));
    assert_eq!(out.calls.len(),1,"{out:?}");
    let call=&out.calls[0];
    assert_eq!(&text[call.reference.clone()],"lookup");
    assert_eq!(&text[call.receiver.clone().unwrap()],"source");
    assert_eq!(&text[call.full.clone()],"source.lookup(id, 2)");
    let args:Vec<_>=call.arguments.iter().map(|r|&text[r.clone()]).collect();
    assert_eq!(args,["id","2"]);
}

pub fn check_cangjie(language:Language){
    let mut parser=cangjie::syntax::load(language).unwrap();
    let names=parse(&mut parser,"package atlas\npublic class Index { }\nprivate func hidden(id: Int64): Int64 { if (id > 0) { let id = 1\n return id }\n return id }");
    check_names(&names,"cj","Index","hidden");
    check_edits(&mut parser,Fixture{
        file:"atlas.cj",
        before:include_bytes!("../../../../fixtures/languages/cangjie/before.cj"),
        after:include_bytes!("../../../../fixtures/languages/cangjie/after.cj"),
        original:[45..51,94..101,133..139,133..143],
        renamed:[45..53,96..103,135..143,135..147],
    },cangjie::syntax::extract);
    let source="package atlas\n// ignored(id)\nclass Reader {\n func read(source: Index, id: Int64): Int64 {\n return source.lookup(id, 2)\n }\n}\n";
    let out=cangjie::syntax::extract(&parse(&mut parser,source)).unwrap();
    assert!(out.declarations.iter().any(|d|d.kind==Kind::Class));
    check_members(&out,source);
    let broken="func read(id: Int64): Int64 { return lookup(id }";
    let result=cangjie::syntax::extract(&parse(&mut parser,broken)).unwrap();
    assert!(!result.diagnostics.is_empty());
    assert!(result.diagnostics.iter().all(|d|broken.get(d.span.clone()).is_some()));
}

pub fn check_arkts(language:Language){
    let mut parser=arkts::syntax::load(language).unwrap();
    let names=parse(&mut parser,"export class Index {}\nfunction hidden(id: number): number { if (id > 0) { let id = 1; return id; } return id; }");
    check_names(&names,"ets","Index","hidden");
    check_edits(&mut parser,Fixture{
        file:"atlas.ets",
        before:include_bytes!("../../../../fixtures/languages/arkts/before.ets"),
        after:include_bytes!("../../../../fixtures/languages/arkts/after.ets"),
        original:[41..47,102..109,141..147,141..151],
        renamed:[41..49,104..111,143..151,143..155],
    },arkts::syntax::extract);
    let source="@Component\nstruct Reader {\n read(source: Index, id: number): number {\n const label: string = 'ignored(id)';\n return source.lookup(id, 2);\n }\n build() {}\n}";
    let out=arkts::syntax::extract(&parse(&mut parser,source)).unwrap();
    assert!(out.declarations.iter().any(|d|d.kind==Kind::Struct));
    assert!(out.decorators.iter().any(|r|&source[r.clone()]=="@Component"));
    check_members(&out,source);
    let broken="@Component\nstruct Reader { build() {";
    let result=arkts::syntax::extract(&parse(&mut parser,broken)).unwrap();
    assert!(!result.diagnostics.is_empty());
    assert!(result.diagnostics.iter().all(|d|broken.get(d.span.clone()).is_some()));
}

fn check_names(parsed:&Parsed,lang:&str,public_name:&str,private_name:&str){
    use triai_analysis::symbols::Key;
    use std::collections::BTreeMap;
    let mut ids=BTreeMap::<Key,u64>::new();
    let mut intern=|k| {
        let next=300+ids.len() as u64;
        (*ids.entry(k).or_insert(next)).into()
    };
    let output=if lang=="cj"{
        cangjie::symbols::extract(parsed,256.into(),&mut intern)
    }else{
        arkts::symbols::extract(parsed,256.into(),&mut intern)
    }.unwrap();
    assert!(output.diagnostics.is_empty(),"{:?}",output.diagnostics);
    let rows=|name:&str|output.facts.iter().filter(|((n,_),_)|n==name).map(|((_,args),span)|(args.clone(),span.clone())).collect::<Vec<_>>();
    let exported:Vec<_>=rows("exported").into_iter().map(|(_,r)|&parsed.source()[r]).collect();
    assert!(exported.contains(&public_name),"{exported:?}");
    assert!(!exported.contains(&private_name));
    assert!(ids.contains_key(&Key::Namespace("type")));
    assert!(ids.contains_key(&Key::Namespace("value")));
    assert!(!rows("bodyScope").is_empty());
    assert!(!rows("scopeLink").is_empty());
    let mut scopes:Vec<_>=rows("lexical").into_iter().filter_map(|(a,r)|{
        (a[2]==0.into() && &parsed.source()[r]=="id").then(||a[1].clone())
    }).collect();
    scopes.sort();
    scopes.dedup();
    assert!(scopes.len()>=2,"{scopes:?}");
}
