//! Inspect the native process after opening LadybugDB, not a compiler's search paths.
#![cfg(feature = "native")]

use lbug::{Connection,Database,SystemConfig};
use std::collections::BTreeSet;

#[cfg(target_os="linux")]
fn loaded() -> Vec<String> {
    std::fs::read_to_string("/proc/self/maps").unwrap().lines()
        .filter_map(|s| s.split_once('/').map(|(_,path)|format!("/{path}"))).collect()
}

#[cfg(target_os="macos")]
fn loaded() -> Vec<String> {
    use std::ffi::{CStr,c_char};
    unsafe extern "C" {
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_name(index:u32) -> *const c_char;
    }
    // SAFETY: dyld owns each NUL-terminated image name. Copy immediately while
    // this single-test process still holds the database and its dependencies.
    unsafe {
        (0.._dyld_image_count()).filter_map(|i| {
            let ptr = _dyld_get_image_name(i);
            (!ptr.is_null()).then(|| CStr::from_ptr(ptr).to_string_lossy().into_owned())
        }).collect()
    }
}

#[cfg(target_os="windows")]
fn loaded() -> Vec<String> {
    let script = format!("(Get-Process -Id {}).Modules.FileName",std::process::id());
    let result = std::process::Command::new("powershell.exe")
        .args(["-NoProfile","-NonInteractive","-Command",&script]).output().unwrap();
    assert!(result.status.success());
    String::from_utf8_lossy(&result.stdout).lines()
        .map(|s| s.replace('\\',"/").to_ascii_lowercase()).collect()
}

fn acceptable(target:&str, libs: &[String]) -> bool {
    let matches = libs.iter().filter(|p| {
        let file = p.rsplit('/').next().unwrap();
        file.starts_with("libstdc++.") || file.starts_with("libc++.") ||
            file == "msvcp140.dll" || file == "msvcp140d.dll"
    }).collect::<BTreeSet<_>>();
    if matches.len()!=1 {return false;}
    let path = matches.first().unwrap();
    match target {
        "linux" => ["/usr/lib/","/lib/","/usr/lib64/","/lib64/"].iter().any(|&root|path.starts_with(root))
            && path.contains("/libstdc++.so.6"),
        "macos" => path.as_str()=="/usr/lib/libc++.1.dylib",
        "windows" => path.ends_with("/windows/system32/msvcp140.dll"),
        _ => false,
    }
}

#[test]
fn loaded_cpp_runtime_matches_host() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::new(dir.path().join("runtime.lbug"),SystemConfig::default()
        .buffer_pool_size(128<<20).max_db_size(1<<34).max_num_threads(2)).unwrap();
    let c = Connection::new(&db).unwrap();
    assert_eq!(c.query("RETURN 42").unwrap().count(), 1);
    let paths = loaded();
    for path in paths.iter().collect::<BTreeSet<_>>() {
        eprintln!("native image: {path}");
    }
    assert!(acceptable(std::env::consts::OS,&paths));
}

#[test]
fn reject_mixed_and_development_libraries() {
    let mac = "/usr/lib/libc++.1.dylib".to_string();
    let dev = "/opt/llvm/lib/libc++.1.dylib".to_string();
    assert!(!acceptable("macos",&[mac,dev.clone()]));
    assert!(!acceptable("macos",&[dev]));
    assert!(!acceptable("linux",&["/home/build/libstdc++.so.6".into()]));
    assert!(!acceptable("windows",&["c:/users/dev/msvcp140.dll".into()]));
}
