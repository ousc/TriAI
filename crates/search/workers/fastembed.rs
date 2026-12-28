//! Standalone launcher for fastembed 5.11 with only ort-load-dynamic enabled.
//! Install alongside the verified runtime. Run via embedding::embed.
use fastembed::{TextEmbedding,TokenizerFiles,UserDefinedEmbeddingModel};
use std::{env,fs,io};
use triai_search::embedding::{Installation,TokenizerBundle,serve};

fn infer(spec:&Installation,text:&str)->io::Result<Vec<f32>>{
    let runtime=env::var_os("ORT_DYLIB_PATH").ok_or(io::ErrorKind::PermissionDenied)?;
    if fs::canonicalize(runtime)?!=spec.runtime.file.canonicalize()?
        || env::current_exe()?.canonicalize()?!=spec.launcher.file.canonicalize()? {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let root=env::current_dir()?;
    let files=TokenizerBundle::load(&root,&spec.tokenizer)?;
    let tokenizer=TokenizerFiles{
        tokenizer_file:files.tokenizer.get().as_bytes().to_vec(),
        config_file:files.config.get().as_bytes().to_vec(),
        special_tokens_map_file:files.special_tokens_map.get().as_bytes().to_vec(),
        tokenizer_config_file:files.tokenizer_config.get().as_bytes().to_vec(),
    };
    let local=UserDefinedEmbeddingModel::new(spec.weights.read_verified(&root)?,tokenizer);
    let mut model=TextEmbedding::try_new_from_user_defined(local,Default::default())
        .map_err(|_|io::Error::other("local model load failed"))?;
    let mut result=model.embed([text],Some(1)).map_err(|_|io::Error::other("inference failed"))?;
    if result.len()!=1{return Err(io::ErrorKind::InvalidData.into());}
    Ok(result.remove(0))
}

fn main()->io::Result<()>{
    let mut args=env::args_os().skip(1);
    let flag=args.next().ok_or(io::ErrorKind::InvalidInput)?;
    if args.next().is_some(){return Err(io::ErrorKind::InvalidInput.into())}
    let key=env::var("TRIAI_MODEL_MANIFEST").map_err(|_|io::ErrorKind::PermissionDenied)?;
    if flag=="--triai-offline-embed"{
        triai_search::embedding::verify_worker_isolation()?;
    }else if flag=="--triai-installed-embed"{
        // The trusted host selected this installed image after checking local
        // consent. Verify the fixed resource layout and pinned bytes before
        // accepting input. The wire request cannot choose another manifest.
        let root=env::current_dir()?.canonicalize()?;
        let offline=Some(std::ffi::OsStr::new("1"));
        if env::var_os("HF_HUB_OFFLINE").as_deref()!=offline
            || env::var_os("TRANSFORMERS_OFFLINE").as_deref()!=offline{
            return Err(io::ErrorKind::PermissionDenied.into())
        }
        triai_search::embedding::verify_installed_worker(&root,&key)?;
    }else{return Err(io::ErrorKind::InvalidInput.into())}
    serve(&env::current_dir()?,&key,io::stdin().lock(),io::stdout().lock(),infer)
}
