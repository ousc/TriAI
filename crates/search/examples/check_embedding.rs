//! Installed-model acceptance. Takes an immutable installation directory and
//! a separately approved manifest SHA-256. Never resolves models or URLs.
use std::{env,fs,io,path::PathBuf,time::Duration};
use triai_search::embedding::{embed,preflight};

fn main()->io::Result<()>{
    let mut args=env::args_os().skip(1);
    let root=PathBuf::from(args.next().ok_or(io::ErrorKind::InvalidInput)?);
    let key=args.next().and_then(|s|s.into_string().ok()).ok_or(io::ErrorKind::InvalidInput)?;
    if args.next().is_some()||!root.is_absolute(){return Err(io::ErrorKind::InvalidInput.into())}
    let manifest=fs::read(root.join("installation.json"))?;
    let bundle=preflight(&root,&manifest,&key)?;
    let mut last=None;
    for text in ["查询 API 调用链","配置文件中的版本约束"]{
        let vector=embed(&root,&manifest,&key,text,Duration::from_secs(120))?;
        // A constant or zero response cannot serve a cosine retrieval index.
        if vector.iter().all(|v|*v==0.0)||last.as_ref()==Some(&vector){
            return Err(io::ErrorKind::InvalidData.into())
        }
        last=Some(vector);
    }
    let record=serde_json::json!({
        "format":"triai-embed-acceptance/1",
        "manifest":key,"model":bundle.model,"license":bundle.license_id,
        "license_sha256":bundle.license.sha256,"weights_sha256":bundle.weights.sha256,
        "tokenizer_sha256":bundle.tokenizer.sha256,"runtime_sha256":bundle.runtime.sha256,
        "launcher_sha256":bundle.launcher.sha256,"dimensions":bundle.dimensions,
        "workers_completed":2,"distinct_finite_vectors":true
    });
    println!("{record}");
    Ok(())
}
