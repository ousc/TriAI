#[cfg(all(feature="native", target_os="macos", any(target_arch="aarch64", target_arch="x86_64")))]
#[path="owner/macos_owner.rs"]
mod macos_owner;

#[cfg(all(feature="native", target_os="macos", any(target_arch="aarch64", target_arch="x86_64")))]
pub(crate) fn main() {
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

    // Only a separately authenticated desktop pipe can return original bytes.
    // Management and terminal launch modes remain unavailable.
    if std::env::args_os().nth(1).is_some()
        || std::env::vars_os().any(|(key, _)| {
            key.as_bytes().starts_with(b"TRIAI_")
                && !(cfg!(feature="search-text") && key.as_bytes() == b"TRIAI_POSITION_GRANT")
                && !matches!(
                    key.to_str(),
                    Some("TRIAI_STORE" | "TRIAI_WORKSPACE" | "TRIAI_CLAUSE_HOST" | "TRIAI_OWNER_PID")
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
pub(crate) fn main(){ linux_entry::run() }

#[cfg(not(all(feature="native", any(
    all(target_os="linux", target_arch="x86_64"),
    all(target_os="macos", any(target_arch="aarch64", target_arch="x86_64"))
))))]
pub(crate) fn main(){
    #[cfg(all(windows,target_arch="x86_64"))]
    {
        use triai_daemon::reader::WindowsReader;
        #[cfg(feature="native")]
        if std::env::args_os().nth(1).is_none() {
            use triai_daemon::service::{Policy, Service};
            let source = cfg!(feature="search-text") && std::env::var_os("TRIAI_POSITION_GRANT").is_some();
            let allowed = std::env::vars_os().all(|(key, _)| {
                let name = key.as_encoded_bytes();
                !name.get(..6).is_some_and(|s| s.eq_ignore_ascii_case(b"TRIAI_"))
                    || name.eq_ignore_ascii_case(b"TRIAI_STORE")
                    || name.eq_ignore_ascii_case(b"TRIAI_WORKSPACE")
                    || name.eq_ignore_ascii_case(b"TRIAI_CLAUSE_HOST")
                    || (source && (name.eq_ignore_ascii_case(b"TRIAI_OWNER_PID")
                        || name.eq_ignore_ascii_case(b"TRIAI_POSITION_GRANT")))
            });
            if allowed && let (Some(root), Ok(workspace)) = (
                std::env::var_os("TRIAI_STORE"), std::env::var("TRIAI_WORKSPACE"),
            ) {
                match Service::<Policy>::launch_windows(std::path::Path::new(&root), &workspace) {
                    Ok(()) => return,
                    Err(code) => eprintln!("triAI service: Windows read service unavailable ({code:?})"),
                }
            } else {
                eprintln!("triAI service: invalid read-only launch options");
            }
            std::process::exit(1);
        }
        // Installation diagnostics have no service grants or runtime reader
        // pin overrides. Never dispatch a mismatched invocation as a service.
        let configured = std::env::vars_os().any(|(key, _)|
            key.as_encoded_bytes().get(..6).is_some_and(|s| s.eq_ignore_ascii_case(b"TRIAI_")));
        let mut args = std::env::args_os().skip(1);
        if !configured && let (Some(flag), argument, None) = (args.next(), args.next(), args.next()) {
            match argument {
                None if flag == "--verify-reader-pair" => {
                    if WindowsReader::verify_installed_pair().is_ok() { return; }
                }
                None if flag == "--verify-reader-startup" => {
                    // SAFETY: single-purpose startup before creating any threads,
                    // listeners or other process launchers. No request is sent.
                    if unsafe { WindowsReader::verify_restricted_startup() }.is_ok() { return; }
                }
                Some(pin) if flag == "--verify-dedicated-reader-startup" => {
                    // The installer verifies the external approval inventory
                    // and retains its file locks across this entire call. A
                    // matching argument is not itself proof of approval. This
                    // branch can only check startup, never authorize a read.
                    if let Some(digest) = approved_daemon_digest(&pin)
                        && WindowsReader::verify_dedicated_startup(&digest, || Ok(())).is_ok()
                    { return; }
                }
                _ => {}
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

#[cfg(all(windows, target_arch = "x86_64"))]
fn approved_daemon_digest(pin: &std::ffi::OsStr) -> Option<[u8; 32]> {
    let text = pin.to_str()?;
    if text.len() != 64 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut digest = [0; 32];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    (digest != [0; 32]).then_some(digest)
}
