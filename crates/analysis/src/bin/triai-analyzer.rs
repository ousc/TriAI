//! One-shot syntax sidecar. The launcher pins the installed resources; stdin
//! contains source bytes only and cannot select another executable.
use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    process::ExitCode,
};
use triai_analysis::{contract::Language, grammar::{Error, Tool}};

const USAGE: &str = "triai-analyzer --version
triai-analyzer --parse cangjie|arkts [--bundle DIR --sha256 HEX | --staged DIR --sha256 HEX]
Read one UTF-8 source from stdin (up to 64 MiB). Output: kind<TAB>start<TAB>end in bytes.
Use an absolute resource directory and a trusted SHA-256 of manifest.json (bundle)
or resources.json (staged). Without flags, use TRIAI_GRAMMAR_DIR and
TRIAI_GRAMMAR_SHA256 for a bundle.";

fn resources(args: &[OsString]) -> Result<Tool, &'static str> {
    let (root, pin, staged) = match args {
        [] => (
            env::var_os("TRIAI_GRAMMAR_DIR").ok_or("MISSING_GRAMMAR")?,
            env::var_os("TRIAI_GRAMMAR_SHA256").ok_or("MISSING_DIGEST")?,
            false,
        ),
        [kind, dir, flag, sha] if (kind == "--bundle" || kind == "--staged") && flag == "--sha256" => {
            (dir.clone(), sha.clone(), kind == "--staged")
        }
        _ => return Err("ARGUMENTS"),
    };
    let root = PathBuf::from(root);
    let pin = pin.to_str().ok_or("BAD_DIGEST")?;
    if !root.is_absolute() { return Err("BAD_DIRECTORY"); }
    if pin.len() != 64 || !pin.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("BAD_DIGEST");
    }
    let tool = if staged { Tool::staged(&root, pin) } else { Tool::bundle(&root, pin) };
    tool.map_err(|err| match err {
        Error::Unsupported => "UNSUPPORTED_TARGET",
        Error::Integrity => "INTEGRITY",
        _ => "BAD_INVENTORY",
    })
}

fn run(args: &[OsString]) -> Result<(), &'static str> {
    let mut out = io::stdout().lock();
    let language = match args {
        [flag] if flag == "--version" || flag == "version" || flag == "-V" => {
            return writeln!(out, "triai-analyzer {}", env!("CARGO_PKG_VERSION")).map_err(|_| "OUTPUT");
        }
        [flag] if flag == "--help" || flag == "-h" => {
            return writeln!(out, "{USAGE}").map_err(|_| "OUTPUT");
        }
        [flag, lang, ..] if flag == "--parse" && lang == "cangjie" => Language::Cangjie,
        [flag, lang, ..] if flag == "--parse" && lang == "arkts" => Language::ArkTs,
        _ => return Err("ARGUMENTS"),
    };
    let grammar = resources(&args[2..])?;
    let mut source = Vec::new();
    io::stdin().lock().take(Tool::MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut source).map_err(|_| "INPUT")?;
    if source.len() > Tool::MAX_SOURCE_BYTES { return Err("INPUT_TOO_LARGE"); }
    let ranges = grammar.parse_source(language, &source).map_err(|err| match err {
        Error::Source => "INVALID_UTF8",
        Error::Timeout => "TIMEOUT",
        Error::Integrity => "INTEGRITY",
        Error::TooLarge => "OUTPUT_TOO_LARGE",
        Error::Execution => "GRAMMAR_EXECUTION",
        _ => "INVALID_OBSERVATIONS",
    })?;
    out.write_all(&ranges).and_then(|()| out.flush()).map_err(|_| "OUTPUT")
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err("ARGUMENTS") => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(code) => {
            eprintln!("triai-analyzer: {code}");
            ExitCode::FAILURE
        }
    }
}
