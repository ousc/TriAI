use std::{env, io, path::Path};
use triai_analysis::production::alignment::{engine, query, verify};
fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let v = match args.as_slice() {
        [cmd, file] if cmd == "verify" => {
            verify::verify(serde_json::from_reader(std::fs::File::open(file)?)?)
        }
        [cmd, input, baseline, calls, cache, output] if cmd == "build" => engine::run(
            Path::new(input),
            Path::new(baseline),
            Path::new(calls),
            Path::new(cache),
            Path::new(output),
        )?,
        [cmd, root, kind, needle] if cmd == "query" => query::query(Path::new(root), kind, needle)?,
        [cmd, root, kind, needle, offset, limit] if cmd == "query" => query::page(
            Path::new(root),
            kind,
            needle,
            offset.parse().map_err(io::Error::other)?,
            limit.parse().map_err(io::Error::other)?,
        )?,
        [cmd, root] if cmd == "index" => {
            query::index(Path::new(root))?;
            return Ok(());
        }
        _ => {
            return Err(io::Error::other(
                "build INPUT BASELINE CALLS CACHE NEW_OUTPUT | query OUTPUT KIND NEEDLE [OFFSET LIMIT] | index OUTPUT",
            ));
        }
    };
    serde_json::to_writer_pretty(io::stdout().lock(), &v)?;
    println!();
    Ok(())
}
