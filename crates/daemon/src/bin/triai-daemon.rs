#[cfg(all(feature="native", target_os="macos", any(target_arch="aarch64", target_arch="x86_64")))]
#[path="owner/macos_owner.rs"]
mod macos_owner;

#[cfg(all(feature="native", target_os="macos", any(target_arch="aarch64", target_arch="x86_64")))]
fn main() {
    use std::os::unix::ffi::OsStrExt;

    if std::env::args_os().skip(1).eq([std::ffi::OsString::from("--verify-reader")])
        && !std::env::vars_os().any(|(key, _)| key.as_bytes().starts_with(b"TRIAI_"))
    {
        if triai_daemon::reader::verify_installed_pair().is_err() {
            eprintln!("triAI service: installed reader verification failed");
            std::process::exit(1);
        }
        return;
    }

    // The macOS binary has only the ordinary local query endpoint. Do not
    // inherit management channels, source grants or terminal launch modes,
    // even if the distribution also compiled repository-sync or search-text.
    if std::env::args_os().nth(1).is_some()
        || std::env::vars_os().any(|(key, _)| {
            key.as_bytes().starts_with(b"TRIAI_")
                && !matches!(
                    key.to_str(),
                    Some("TRIAI_STORE" | "TRIAI_WORKSPACE" | "TRIAI_OWNER_PID")
                )
        })
    {
        eprintln!("triAI service: unsupported read-only launch options");
        std::process::exit(1);
    }
    if macos_owner::supervise_owner().is_err() {
        eprintln!("triAI service: invalid desktop owner");
        std::process::exit(1);
    }
    // Service preparation checks the actual sibling reader before READY.
    if let Err(error) = triai_daemon::service::launch() {
        eprintln!("triAI service: {error:?}");
        std::process::exit(1);
    }
}

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
#[path="owner/linux_entry.rs"]
mod linux_entry;

#[cfg(all(feature="native",target_os="linux",target_arch="x86_64"))]
fn main(){ linux_entry::run() }

#[cfg(not(all(feature="native", any(
    all(target_os="linux", target_arch="x86_64"),
    all(target_os="macos", any(target_arch="aarch64", target_arch="x86_64"))
))))]
fn main(){
    #[cfg(all(windows,target_arch="x86_64"))]
    {
        use triai_daemon::reader::WindowsReader;
        let mut args = std::env::args_os().skip(1);
        if let (Some(flag), None) = (args.next(), args.next()) {
            // No path arguments, runtime pin overrides or inherited service grants.
            let configured = std::env::vars_os().any(|(key, _)|
                key.as_encoded_bytes().get(..6).is_some_and(|s| s.eq_ignore_ascii_case(b"TRIAI_")));
            if !configured && flag == "--verify-reader-pair" {
                if WindowsReader::verify_installed_pair().is_ok() { return; }
            } else if !configured && flag == "--verify-reader-startup" {
                // SAFETY: single-purpose startup before creating any threads,
                // listeners or other process launchers. No request is sent.
                if unsafe { WindowsReader::verify_restricted_startup() }.is_ok() { return; }
            }
        }
        eprintln!("triAI service: reader diagnostics unavailable or rejected");
        std::process::exit(1);
    }
    #[cfg(target_os="macos")]
    eprintln!("triAI service requires native storage and a macOS arm64 or x86_64 isolated reader");
    #[cfg(not(any(target_os="macos",all(windows,target_arch="x86_64"))))]
    eprintln!("triAI service requires native storage and a Linux x86_64 isolated reader");
    #[cfg(not(all(windows,target_arch="x86_64")))]
    std::process::exit(1);
}
