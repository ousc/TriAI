mod windows {
    include!("../windows-native.rs");

    pub(super) fn configure() {
        main();
    }
}

fn main() {
    use std::env;
    windows::configure();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(triai_mac_internal_adhoc)");
    for key in [
        "TRIAI_MAC_INTERNAL_ADHOC",
        "TRIAI_MAC_READER_TEAM",
        "TRIAI_MAC_READER_CDHASH",
        "TRIAI_INSTALLED_READER_SHA256",
        "TRIAI_MAC_READER_PROTOCOL",
        "TRIAI_READER_PROBE",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let Some(mode) = env::var_os("TRIAI_MAC_INTERNAL_ADHOC") else { return };
    // This is an opt-in for the private installer producer only. Neither
    // --all-features nor a missing Developer ID team selects this mode.
    assert!(
        mode == "1"
            && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
            && env::var("PROFILE").as_deref() == Ok("release")
            && env::var_os("CARGO_FEATURE_NATIVE").is_some()
            && env::var_os("TRIAI_MAC_READER_TEAM").is_none()
            && env::var_os("TRIAI_MAC_READER_PROTOCOL").is_none()
            && env::var_os("TRIAI_READER_PROBE").is_none(),
        "internal ad hoc signing requires a separate release-mode native Mac daemon build"
    );
    for (key, size) in [("TRIAI_MAC_READER_CDHASH", 40), ("TRIAI_INSTALLED_READER_SHA256", 64)] {
        let value = env::var(key).expect("internal Mac daemon requires both signed reader pins");
        assert!(
            value.len() == size && value.bytes().any(|b| b != b'0')
                && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "invalid internal reader pin: {key}"
        );
    }
    println!("cargo:rustc-cfg=triai_mac_internal_adhoc");
}
