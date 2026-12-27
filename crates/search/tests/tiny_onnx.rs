//! Project-authored Apache-2.0 ONNX fixture. No third-party weights or model
//! resolver. TRIAI_TINY_DIR optionally exports the three assets to a NEW path.
//! Real inference is opt-in, using the installed workers/fastembed.rs executable
//! and CPU ONNX Runtime. Supply both trusted paths and independent SHA-256 pins.
//! cargo test --locked --offline -p triai-search --test tiny_onnx -- --nocapture
//! cargo test --locked --offline -p triai-search --test tiny_onnx -- --ignored --exact isolated_fastembed_cpu --nocapture

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::{Path, PathBuf}};
use triai_search::embedding::{Asset, TokenizerBundle};

const LICENSE: &[u8] = include_bytes!("../../../LICENSE");
const MODEL: &str = "triai-fixture-wordlevel-onnx-1";
const QUERIES: [&str; 2] = ["查询 API 调用链", "配置文件中的版本约束"];

fn digest(data:&[u8])->String { format!("{:x}", Sha256::digest(data)) }

// The fixture needs only length-delimited fields and positive varints.
// Build protobuf bytes directly so the offline test has no Python/ONNX SDK
// requirement. These functions serialize a graph and never evaluate it.
fn varint(mut n:usize, out:&mut Vec<u8>){
    while n>=128 {
        out.push(((n&127) as u8)|128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn number(tag:u8,n:usize)->Vec<u8>{
    let mut data=vec![tag<<3];
    varint(n,&mut data);
    data
}
fn field(tag:u8,bytes:impl AsRef<[u8]>)->Vec<u8>{
    let bytes=bytes.as_ref();
    let mut data=vec![(tag<<3)|2];
    varint(bytes.len(),&mut data);
    data.extend_from_slice(bytes);
    data
}
fn tensor(name:&str,output:bool)->Vec<u8>{
    let mut dims=[field(1,field(2,"batch")),field(1,field(2,"sequence"))].concat();
    if output {dims.extend(field(1,number(1,2)));}
    let tensor=[number(1,if output {1}else{7}),field(2,dims)].concat();
    [field(1,name),field(2,field(1,tensor))].concat()
}
fn graph()->Vec<u8>{
    // FLOAT[6,2], indexed by WordLevel token ID. Unknown tokens differ from
    // both query classes. Padding is zero. Repeated terms in the first
    // query make the expected axis invariant under mean vs first pooling.
    let table:[f32;12]=[0.,0., -1.,-1., 1.,0., 1.,0., 1.,0., 0.,1.];
    let bytes=table.into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>();
    let weights=[field(1,[6u8,2]),number(2,1),field(8,"vectors"),field(9,bytes)].concat();
    let mask=[field(1,"input_ids"),field(1,"attention_mask"),field(2,"active"),field(4,"Mul")].concat();
    let gather=[field(1,"vectors"),field(1,"active"),field(2,"last_hidden_state"),field(4,"Gather")].concat();
    let graph=[field(1,mask),field(1,gather),field(2,MODEL),field(5,weights),
               field(11,tensor("input_ids",false)),field(11,tensor("attention_mask",false)),
               field(12,tensor("last_hidden_state",true))].concat();
    // IR 8, standard ONNX operator set 13.
    [number(1,8),field(2,"triAI"),field(7,graph),field(8,number(2,13))].concat()
}

fn tokenizer()->Vec<u8>{
    serde_json::to_vec(&json!({
        "tokenizer":{
            "version":"1.0","truncation":null,"padding":null,"added_tokens":[],
            "normalizer":null,"pre_tokenizer":{"type":"WhitespaceSplit"},
            "post_processor":null,"decoder":null,
            "model":{"type":"WordLevel","unk_token":"[UNK]",
                "vocab":{"[PAD]":0,"[UNK]":1,"查询":2,"API":3,"调用链":4,"配置文件中的版本约束":5}}
        },
        "config":{"model_type":"bert","pad_token_id":0,"vocab_size":6,
                  "hidden_size":2,"max_position_embeddings":16},
        "special_tokens_map":{"pad_token":"[PAD]","unk_token":"[UNK]"},
        "tokenizer_config":{"model_max_length":16,"pad_token":"[PAD]","unk_token":"[UNK]"}
    })).unwrap()
}

fn assets(root:&Path)->[Asset;3]{
    fs::create_dir(root).unwrap();
    [("LICENSE",LICENSE.to_vec()),("tokenizer.json",tokenizer()),("model.onnx",graph())]
        .map(|(name,data)|{
            fs::write(root.join(name),&data).unwrap();
            Asset{file:name.into(),sha256:digest(&data)}
        })
}

#[test]
fn deterministic_onnx_and_wordlevel_assets(){
    let dir=tempfile::tempdir().unwrap();
    let root=std::env::var_os("TRIAI_TINY_DIR").map(PathBuf::from)
        .unwrap_or_else(||dir.path().join("fixture"));
    let [license,tokens,weights]=assets(&root);
    let rebuilt=assets(&dir.path().join("rebuilt"));
    for (original,copy) in [&license,&tokens,&weights].into_iter().zip(&rebuilt){
        assert_eq!(original.sha256,copy.sha256);
        assert_eq!(original.read_verified(&root).unwrap(),
                   copy.read_verified(&dir.path().join("rebuilt")).unwrap());
    }
    let license_text = std::str::from_utf8(LICENSE).unwrap().trim_start();
    assert!(license_text.starts_with("Apache License"));
    assert!(license_text.contains("Version 2.0, January 2004"));
    let bundle=TokenizerBundle::load(&root,&tokens).unwrap();
    let spec:Value=serde_json::from_str(bundle.tokenizer.get()).unwrap();
    let vocab=&spec["model"]["vocab"];
    let ids=QUERIES.map(|q|q.split_whitespace().map(|s|vocab[s].as_u64().unwrap()).collect::<Vec<_>>());
    assert_eq!(ids,[vec![2,3,4],vec![5]]);
    assert_eq!(vocab.as_object().unwrap().len(),6);
    let negative=dir.path().join("rebuilt");
    fs::remove_file(negative.join("LICENSE")).unwrap();
    assert!(license.read_verified(&negative).is_err());
    let mut bytes=graph();
    bytes[0]^=1;
    fs::write(negative.join("model.onnx"),bytes).unwrap();
    assert!(weights.read_verified(&negative).is_err());
    println!("{}",json!({"model":MODEL,"license_id":"Apache-2.0","license":license,
        "tokenizer":tokens,"weights":weights,"dimensions":2,"inference":false}));
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
#[ignore = "requires approved local fastembed worker and CPU libonnxruntime, with independent digest pins"]
fn isolated_fastembed_cpu(){
    use std::{env, time::Duration};
    use triai_search::embedding::{Installation,embed,preflight};
    let dir=tempfile::tempdir().unwrap();
    let root=dir.path().join("install");
    let [license,tokenizer,weights]=assets(&root);
    let installed=|key:&str,name:&str|{
        let path=PathBuf::from(env::var_os(key).unwrap_or_else(||panic!("missing {key}")));
        assert!(path.is_absolute()&&path.is_file());
        let sha256=env::var(format!("{key}_SHA256")).expect("provide independently approved asset digest");
        fs::copy(&path,root.join(name)).unwrap();
        let asset=Asset{file:name.into(),sha256};
        asset.read_verified(&root).expect("installation digest mismatch");
        asset
    };
    let spec=Installation{
        model:MODEL.into(),license_id:"Apache-2.0".into(),dimensions:2,license,tokenizer,weights,
        runtime:installed("TRIAI_ORT_LIBRARY","libonnxruntime.so"),
        launcher:installed("TRIAI_FASTEMBED_WORKER","worker"),
    };
    let manifest=serde_json::to_vec(&spec).unwrap();
    let key=digest(&manifest);
    fs::write(root.join("installation.json"),&manifest).unwrap();
    let check=||preflight(&root,&manifest,&key);
    check().unwrap();
    let run=|query|embed(&root,&manifest,&key,query,Duration::from_secs(120));
    let unloaded=||!fs::read_to_string("/proc/self/maps").unwrap().contains("libonnxruntime");
    assert!(unloaded());
    // Both failures must originate in the parent preflight, before exec.
    fs::remove_file(root.join("LICENSE")).unwrap();
    assert_eq!(run(QUERIES[0]).unwrap_err().kind(),std::io::ErrorKind::NotFound);
    fs::write(root.join("LICENSE"),LICENSE).unwrap();
    let mut damaged=graph();
    damaged[0]^=1;
    fs::write(root.join("model.onnx"),damaged).unwrap();
    assert_eq!(run(QUERIES[0]).unwrap_err().kind(),std::io::ErrorKind::InvalidData);
    fs::write(root.join("model.onnx"),graph()).unwrap();
    check().unwrap();
    for (query,expected) in QUERIES.into_iter().zip([[1f32,0.],[0.,1.]]){
        let result=run(query).expect("isolated fastembed inference");
        assert_eq!(result.len(),2);
        for (value,want) in result.into_iter().zip(expected){
            assert!(value.is_finite()&&(value-want).abs()<1e-5);
        }
        assert!(unloaded());
    }
    println!("{}",json!({"model":MODEL,"manifest":key,"installation":spec,"workers_completed":2,
        "axes_verified":true,"runtime_absent_from_parent":true,"missing_license_rejected":true,
        "modified_weights_rejected":true}));
}
