//! Only parsed URL fields are passed to the shared policy. Hash fragments
//! encode in-app routes, never additional privileges.
use crate::policy::Page;
pub use crate::policy::MAIN;

pub fn page(url: &tauri::Url) -> Page<'_> {
    Page {
        scheme: url.scheme(),
        host: url.host_str(),
        port: url.port(),
        user_info: !url.username().is_empty() || url.password().is_some(),
        path: url.path(),
        has_query: url.query().is_some(),
    }
}

pub fn allows(label: &str, url: &tauri::Url) -> bool {
    page(url).allows(cfg!(feature = "custom-protocol"), MAIN, label)
}

#[cfg(feature = "offline-smoke")]
pub fn probe(url: &tauri::Url) -> bool {
    page(url).local(true) && url.path() == "/__triai_smoke_ready" && url.fragment().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkit_initial_document() {
        let root = "tauri://localhost".parse().unwrap();
        assert_eq!(allows(MAIN, &root), cfg!(all(not(windows), feature = "custom-protocol")));
        assert!(!allows("secondary", &root));
        assert!(!allows(MAIN, &"tauri://localhost?remote=1".parse().unwrap()));
    }

    #[test]
    fn main_window_only() {
        let base = if cfg!(feature = "custom-protocol") {
            if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }
        } else {
            "http://127.0.0.1:5173"
        };
        let page = format!("{base}/index.html#/overview").parse().unwrap();
        assert!(allows(MAIN, &page));
        assert!(!allows("secondary", &page));
        for suffix in ["/assets/other.js", "/index.html?file=secret", "/etc/config",
                       "/__triai_smoke_ready", "/index.html/other"] {
            assert!(!allows(MAIN, &format!("{base}{suffix}").parse().unwrap()));
        }
    }
}
