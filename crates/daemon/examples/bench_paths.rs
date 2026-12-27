//! Driver for tools/bench. Not a production endpoint.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "../../../tools/bench/service.rs"]
mod service;

fn main() {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    service::run();
}
