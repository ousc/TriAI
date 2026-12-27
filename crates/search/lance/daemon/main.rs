//! Linux daemon variant with a linked, offline LanceDB provider.
//! The reader is always built separately without native or vector features.
#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("Local LanceDB service requires Linux x86_64");

mod backend;
#[path = "../../../daemon/src/bin/owner/linux_entry.rs"]
mod linux_entry;

fn main() {
    use std::sync::Arc;
    use triai_daemon::service::text::register_vector;
    if backend::new().and_then(|b| register_vector(Arc::new(b))).is_err() {
        eprintln!("triAI service: vector backend initialization failed");
        std::process::exit(1);
    }
    linux_entry::run();
}
