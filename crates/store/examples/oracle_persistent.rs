#[cfg(feature = "native")]
#[path = "../../../tools/oracle/persistent.rs"]
mod backend;

#[cfg(feature = "native")]
fn main() {
    backend::run();
}

#[cfg(not(feature = "native"))]
fn main() {
    eprintln!("oracle_persistent requires --features native");
    std::process::exit(2);
}
