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
        eprintln!("triAI bootstrap: {code}");
        std::process::exit(1);
    }
}
