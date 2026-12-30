use std::{io, path::PathBuf};
fn main() -> io::Result<()> {
    let a: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if a.len() == 1 && a[0].as_os_str() == "--live" {
        return live();
    }
    if a.len() == 3 && a[0].as_os_str() == "--component-imports" {
        return triai_analysis::production::architecture::component_imports(&a[1], &a[2]);
    }
    if a.len() == 3 && a[0].as_os_str() == "--component-tree" {
        return triai_analysis::production::architecture::component_tree(&a[1], &a[2]);
    }
    if a.len() == 3 && a[0].as_os_str() == "--hierarchy" {
        return triai_analysis::production::architecture::hierarchy_index(&a[1], &a[2]);
    }
    if a.len() == 3 && a[0].as_os_str() == "--components" {
        return triai_analysis::production::architecture::components_index(&a[1], &a[2]);
    }
    if a.len() == 3 && a[0].as_os_str() == "--atlas" {
        return triai_analysis::production::architecture::atlas_index(&a[1], &a[2]);
    }
    if a.len() == 3 && a[0].as_os_str() == "--contracts" {
        return triai_analysis::production::architecture::contracts_index(&a[1], &a[2]);
    }
    if a.len() == 2 && a[0].as_os_str() == "--project" {
        return triai_analysis::production::architecture::project(&a[1]);
    }
    if !(3..=4).contains(&a.len()) {
        return Err(io::Error::other(
            "triai-architecture INPUT OUTPUT CACHE [PREVIOUS_OUTPUT]",
        ));
    }
    triai_analysis::production::architecture::run(
        &a[0],
        &a[1],
        &a[2],
        a.get(3).map(|p| p.as_path()),
    )
}

// The dev bridge retains Git access. This process receives only the active
// manifest and its selected UTF-8 blobs, never a repository or cache path.
fn live() -> io::Result<()> {
    use std::io::{BufRead, Write};
    use triai_analysis::production::architecture::Live;
    #[derive(serde::Deserialize)]
    struct Manifest {
        repo: String,
        commit: String,
        files: Vec<String>,
    }
    let mut input = io::stdin().lock().lines();
    let head = input
        .next()
        .transpose()?
        .ok_or_else(|| io::Error::other("missing manifest"))?;
    let Manifest {
        repo,
        commit,
        files,
    } = serde_json::from_str(&head)?;
    let mut live = Live::new(&repo, &commit, files.iter().cloned());
    let paths: Vec<_> = files.iter().filter(|p| live.wants(p)).collect();
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &paths)?;
    writeln!(stdout)?;
    stdout.flush()?;
    for path in paths {
        let raw = input
            .next()
            .transpose()?
            .ok_or_else(|| io::Error::other("missing blob"))?;
        if let Some(text) = serde_json::from_str::<Option<String>>(&raw)? {
            live.scan(path, &text)?;
        }
    }
    serde_json::to_writer(&mut stdout, &live.finish()?)?;
    writeln!(stdout)
}
