//! Standalone dual parser for the isolated grammar build. No driver, compiler
//! or language server is required at runtime. One stdin source per process.
#[path = "../support/languages.rs"]
mod languages;

use std::io::{self, Read, Write};
use triai_analysis::{arkts, cangjie, syntax::Version};

fn parse(language: &str) -> Result<(), String> {
    let mut source = Vec::new();
    // The parser uses u32 byte positions. Bound stdin independently of EOF.
    const LIMIT: usize = 64 * 1024 * 1024;
    io::stdin().lock().take((LIMIT + 1) as u64)
        .read_to_end(&mut source).map_err(|e| e.to_string())?;
    if source.len() > LIMIT {
        return Err("input exceeds 64 MiB".into());
    }
    let version = Version {
        file: b"stdin".to_vec(),
        revision: "single-request".into(),
    };
    let result = match language {
        "cangjie" => cangjie::syntax::load(tree_sitter_cangjie::LANGUAGE.into())
            .and_then(|mut p| p.parse(version, &source, None))
            .and_then(|p| cangjie::syntax::extract(&p)),
        "arkts" => arkts::syntax::load(tree_sitter_arkts::LANGUAGE.into())
            .and_then(|mut p| p.parse(version, &source, None))
            .and_then(|p| arkts::syntax::extract(&p)),
        _ => return Err("expected cangjie or arkts".into()),
    }
    .map_err(|e| format!("parse failed: {e:?}"))?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut emit = |name: &str, span: std::ops::Range<usize>| {
        writeln!(out, "{name}\t{}\t{}", span.start, span.end).map_err(|e| e.to_string())
    };
    for d in result.declarations {
        emit("declaration", d.name)?;
    }
    for c in result.calls {
        emit("reference", c.reference)?;
        emit("call", c.full)?;
    }
    for diagnostic in result.diagnostics {
        emit("diagnostic", diagnostic.span)?;
    }
    out.flush().map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, language] if flag == "--parse" => return parse(language),
        [] => {}
        _ => return Err("usage: probe [--parse cangjie|arkts]".into()),
    }
    let cj: tree_sitter::Language = tree_sitter_cangjie::LANGUAGE.into();
    let ark: tree_sitter::Language = tree_sitter_arkts::LANGUAGE.into();
    assert_eq!(cj.abi_version(), 14);
    assert_eq!(ark.abi_version(), 14);
    languages::check_cangjie(cj);
    languages::check_arkts(ark);
    println!(
        "triai-grammar-probe/1 {} {} cangjie=14 arkts=14 ranges=4",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    Ok(())
}
