// LadybugDB takes UTF-8 but uses narrow std::filesystem conversions for
// database claims and spill-file cleanup. Set the code page on each final
// executable, including the integration tests, without changing the machine.
fn main() {
    use std::{env, path::PathBuf};
    println!("cargo:rerun-if-changed=../windows-native.rs");
    println!("cargo:rerun-if-changed=../windows-native.manifest");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none()
        || env::var("TARGET").as_deref() != Ok("x86_64-pc-windows-msvc")
    {
        return;
    }
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let manifest = root.parent().unwrap().join("windows-native.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}
