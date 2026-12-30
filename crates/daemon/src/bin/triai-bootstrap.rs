//! Trusted host operation. Each --allow authorizes the selected commit of one
//! local checkout, including its tracked language files and identifier index.
//! A desktop receipt alone never grants access. No listener or update mode.
#[cfg(any(all(any(target_os = "linux", windows), target_arch = "x86_64"), all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod bootstrap;

fn main() {
    #[cfg(any(all(any(target_os = "linux", windows), target_arch = "x86_64"), all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))))]
    let result = bootstrap::run();
    #[cfg(not(any(all(any(target_os = "linux", windows), target_arch = "x86_64"), all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64")))))]
    let result: Result<(), &str> = Err("UNSUPPORTED");
    if let Err(code) = result {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "triAI bootstrap: {code}");
        #[cfg(windows)]
        let status = match code {
            "STALE" => triai_daemon::selection_binding::SELECTION_CHANGED as i32,
            "FORBIDDEN" | "NO_GRANT" => triai_daemon::selection_binding::SELECTION_DENIED as i32,
            "NO_SOURCES" => triai_daemon::selection_binding::NO_SOURCES as i32,
            "INVALID_SOURCES" => triai_daemon::selection_binding::INVALID_SOURCES as i32,
            "OFFLINE" => triai_daemon::selection_binding::OFFLINE as i32,
            _ => 1,
        };
        #[cfg(not(windows))]
        let status = 1;
        std::process::exit(status);
    }
}
