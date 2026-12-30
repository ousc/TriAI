use std::{io, path::PathBuf};
fn main() -> io::Result<()> {
    let a: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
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
