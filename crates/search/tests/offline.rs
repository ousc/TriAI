//! Archive-only leg of offline acceptance. No installed vector model or
//! full-text service is needed. The unavailable channels cannot claim hits.
use sha2::{Digest, Sha256};
use std::{fs, path::Path, thread};
use triai_core::{
    package::{Nat, ObjectId, Package, identity_key},
    plan::Plan,
    query::BoundQuery,
    search::{Coverage, Error, Index, Mode, Request, Scope, TextConfig, VectorConfig},
};
use triai_search::{
    chunks::{Corpus, Kind, Span},
    retrieve::retrieve,
    review::Input,
};

fn archive(path: &Path, id: &str, symbol: &str, document: &str) {
    let code = format!("func {symbol}() {{}}\r\n");
    let code_id = ObjectId::Name("unit.cj".into());
    let doc_id = ObjectId::Name("contract.md".into());
    let row = ("treeOf".into(), vec![256.into(), 257.into()]);
    let package = Package {
        schema: "triai/1".into(),
        release: id.into(),
        parent: None,
        ids: (0..=4).chain(256..=257).map(Nat::from).collect(),
        dictionary: vec![
            (256.into(), "revision".into(), identity_key(&[id])),
            (257.into(), "tree".into(), identity_key(&[id])),
        ],
        rows: vec![row.clone()],
        objects: vec![
            (code_id.clone(), code.into_bytes()),
            (doc_id, document.as_bytes().to_vec()),
            (ObjectId::Name("private".into()), b"secret".to_vec()),
        ],
        sources: vec![(row, code_id, 0.into(), 4.into(), "capture".into())],
        approvals: vec![],
    };
    fs::write(path, serde_json::to_vec(&package).unwrap()).unwrap();
}

fn restore(path: &Path) -> (Package, Corpus) {
    let raw = fs::read(path).unwrap();
    let p = Package::parse(&raw).unwrap();
    let scope = Scope {
        workspace: "proj".into(),
        release: p.release.clone(),
        rules: "rules".into(),
        build: "build".into(),
        manifest: format!("{:x}", Sha256::digest(&raw)),
    };
    let spans = p.objects.iter().filter_map(|(object, bytes)| {
        let (entity, kind, lo, hi) = match object {
            ObjectId::Name(n) if n == "unit.cj" => (
                256,
                Kind::Symbol,
                5,
                bytes.iter().position(|b| *b == b'(').unwrap(),
            ),
            ObjectId::Name(n) if n == "contract.md" => (257, Kind::Document, 0, bytes.len()),
            _ => return None,
        };
        Some(Span {
            entity: Nat::from(entity),
            kind,
            object: object.clone(),
            lo,
            hi,
        })
    });
    let corpus = Corpus::build(&scope, &p, "utf8", 5, spans).unwrap();
    (p, corpus)
}

#[test]
fn concurrent_reopened_versions_search_only_authorized_archive_ranges() {
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let new = root.path().join("new");
    archive(&old, "old", "sendOld", "# sendOld\r\n旧契约");
    archive(&new, "new", "sendNew", "# sendNew\r\n新契约");
    let (old_package, old) = restore(&old);
    let (new_package, new) = restore(&new);
    let t = TextConfig {
        tokenizer: "local".into(),
        chunker: old.chunker().into(),
        generation: "1".into(),
    };
    let v = VectorConfig {
        tokenizer: "local".into(),
        chunker: old.chunker().into(),
        generation: "1".into(),
        dimensions: 2,
        model: "uninstalled".into(),
        distance: "cosine".into(),
    };
    let plan = Plan::embedded().unwrap();
    let check = |p: &Package, corpus: &Corpus, needle: &str, absent: &str| {
        let request = Request {
            text: needle,
            authorization: "reader",
            mode: Mode::Hybrid,
            window: "frozen",
            limit: 1,
        };
        let exact = BoundQuery::new(&p.release, Some(p), &plan, 1_000).unwrap();
        let ask = r#"["atom","R03",256,1,257]"#;
        assert_eq!(exact.ask(ask), Ok(true));
        let window = retrieve(
            corpus,
            &request,
            (&t, &Index::Missing),
            (&v, &Index::Missing),
            |_| panic!("offline"),
        )
        .unwrap();
        assert_eq!(window.result().coverage, Coverage::Partial);
        assert_eq!(window.result().unavailable, [Mode::Text, Mode::Vector]);
        let page = window.page("reader", 0).unwrap();
        assert_eq!(page.items[0].entity, Nat::from(256));
        assert_eq!(
            window.page("reader", page.next.unwrap()).unwrap().items[0].entity,
            Nat::from(257)
        );
        for term in [absent, "secret"] {
            let req = Request {
                text: term,
                mode: Mode::Exact,
                ..request
            };
            assert!(
                retrieve(
                    corpus,
                    &req,
                    (&t, &Index::Missing),
                    (&v, &Index::Missing),
                    |_| panic!()
                )
                .unwrap()
                .result()
                .candidates
                .is_empty()
            );
        }
        let req = Request {
            mode: Mode::Vector,
            ..request
        };
        assert!(matches!(
            retrieve(
                corpus,
                &req,
                (&t, &Index::Missing),
                (&v, &Index::Missing),
                |_| panic!()
            ),
            Err(Error::IndexNotReady)
        ));
        assert_eq!(exact.ask(ask), Ok(true));
        let input = Input::freeze(258.into(), &window);
        assert!(
            input
                .candidates
                .iter()
                .flat_map(|c| &c.excerpts)
                .all(|piece| piece.span.object != ObjectId::Name("private".into()))
        );
    };
    thread::scope(|s| {
        s.spawn(|| check(&old_package, &old, "sendOld", "sendNew"));
        s.spawn(|| check(&new_package, &new, "sendNew", "sendOld"));
    });
    let request = Request {
        text: "sendOld",
        authorization: "reader",
        mode: Mode::Vector,
        window: "old",
        limit: 1,
    };
    let stale = Index::Ready(old.scope().clone(), v.clone());
    assert!(matches!(
        retrieve(
            &new,
            &request,
            (&t, &Index::Missing),
            (&v, &stale),
            |_| panic!()
        ),
        Err(Error::IndexNotReady)
    ));
}

#[cfg(feature="text")]
#[test]
fn two_tantivy_generations_survive_restart_and_hybrid_falls_back_after_removal(){
    use triai_search::{catalog::{Catalog,Key},text::{self,Text}};
    use triai_core::search::Source;
    let dir=tempfile::tempdir().unwrap();
    let old=dir.path().join("a");
    let new=dir.path().join("b");
    archive(&old,"a","dispatch","旧消息队列");
    archive(&new,"b","Dispatch","新消息队列");
    let (_,a)=restore(&old);
    let (_,b)=restore(&new);
    let t=TextConfig{tokenizer:text::TOKENIZER.into(),chunker:a.chunker().into(),generation:"one".into()};
    let v=VectorConfig{model:"unavailable".into(),tokenizer:"local".into(),chunker:a.chunker().into(),
        dimensions:2,distance:"cosine".into(),generation:"one".into()};
    let root=dir.path().join("indexes");
    {
        let catalog=Catalog::open(&root).unwrap();
        for corpus in [&a,&b]{drop(Text::build(&catalog,corpus,&t).unwrap());}
    }
    let catalog=Catalog::open(&root).unwrap();
    let run=|c:&Corpus,needle:&str,obsolete:&str|{
        let request=Request{text:needle,authorization:"reader",mode:Mode::Text,window:"one",limit:2};
        let window=text::local(&catalog,c,&request,&t,&v).unwrap();
        assert_eq!(window.result().candidates.len(),1);
        let req=Request{text:obsolete,..request};
        assert!(text::local(&catalog,c,&req,&t,&v).unwrap().result().candidates.is_empty());
    };
    thread::scope(|s|{
        s.spawn(||run(&a,"旧消息队列","Dispatch"));
        s.spawn(||run(&b,"新消息队列","dispatch"));
    });
    let keep=Key::new(a.scope(),&Source::Text(t.clone())).unwrap();
    assert_eq!(catalog.collect(&[keep].into()).unwrap(),1);
    let req=Request{text:"新消息队列",authorization:"reader",mode:Mode::Hybrid,window:"after",limit:2};
    let result=text::local(&catalog,&b,&req,&t,&v).unwrap();
    assert_eq!(result.result().coverage,Coverage::Partial);
    assert_eq!(result.result().unavailable,[Mode::Text,Mode::Vector]);
    assert_eq!(result.result().candidates.len(),1);
    run(&a,"旧消息队列","Dispatch");
}
