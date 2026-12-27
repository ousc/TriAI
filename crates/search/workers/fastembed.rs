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
    triai_search::embedding::verify_worker_isolation()?;
    if env::args_os().nth(1).as_deref()!=Some(std::ffi::OsStr::new("--triai-offline-embed")){
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let key=env::var("TRIAI_MODEL_MANIFEST").map_err(|_|io::ErrorKind::PermissionDenied)?;
    serve(&env::current_dir()?,&key,io::stdin().lock(),io::stdout().lock(),infer)
}
