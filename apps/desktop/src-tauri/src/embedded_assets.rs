//! Headless checks of the same Tauri Context used by the packaged application.
//! No WebView, development server or runtime file reads. Use Assets::get
//! directly: a missing JS path must not pass because of an SPA HTML fallback.
use super::{app_context, local};
use serde_json::Value;
use std::collections::BTreeSet;
use tauri::utils::assets::AssetKey;

const CHUNKS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/embedded_chunks.rs"));
const MANIFEST: &str = include_str!("../../dist/.vite/manifest.json");

#[test]
fn packaged_page_references_local_entry_and_styles() {
    let context = app_context();
    let page = context.assets().get(&AssetKey::from("index.html")).expect("内嵌入口缺失");
    let html = std::str::from_utf8(&page).expect("内嵌入口不是 UTF-8");
    assert_eq!(html.matches("id=\"root\"").count(), 1);
    assert!(html.contains("triAI"));
    assert!(!html.contains("127.0.0.1:5173") && !html.contains("/@vite/client"));
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let entry = &manifest["index.html"];
    let script = entry["file"].as_str().unwrap();
    assert!(script.ends_with(".js") && html.contains(&format!("src=\"./{script}\"")));
    let styles = entry["css"].as_array().expect("入口样式缺失");
    assert!(!styles.is_empty());
    for style in styles {
        let css = style.as_str().unwrap();
        assert!(css.ends_with(".css") && html.contains(&format!("href=\"./{css}\"")));
    }
    let bundled: BTreeSet<_> = CHUNKS.iter().map(|(path, _)| *path).collect();
    for attribute in ["src=\"", "href=\""] {
        for fragment in html.split(attribute).skip(1) {
            let url = fragment.split_once('"').unwrap().0;
            let name = url.strip_prefix("./").expect("入口引用了非本地资源");
            assert!(bundled.contains(name), "入口引用未列入发布清单的资源 {name}");
            assert!(context.assets().get(&AssetKey::from(name)).is_some(), "缺少 {name}");
        }
    }
}

#[test]
fn packaged_chunks_match_vite_including_lazy_application() {
    let context = app_context();
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    let app = manifest["src/App.tsx"]["file"].as_str().expect("缺少正式应用模块");
    assert!(CHUNKS.iter().any(|(name, _)| *name == app));
    for &(name, expected) in CHUNKS {
        let embedded = context.assets().get(&AssetKey::from(name))
            .unwrap_or_else(|| panic!("Tauri 未内嵌 {name}"));
        assert!(!embedded.is_empty() && embedded.as_ref() == expected, "资源内容不一致 {name}");
    }
}

#[test]
fn absent_assets_and_unapproved_navigation_are_rejected() {
    let context = app_context();
    for name in [
        "assets/__missing__.js", "assets/__missing__.css", "src/main.tsx",
        "src/App.tsx", ".env", "../Cargo.toml", "tauri.conf.json", "src/bridge.js",
    ] {
        assert!(context.assets().get(&AssetKey::from(name)).is_none(), "意外内嵌 {name}");
    }
    for url in [
        "http://127.0.0.1:5173/", "http://localhost:5173/", "https://example.invalid/",
        "file:///index.html",
    ] {
        assert!(!local(&url.parse().unwrap()), "意外允许导航到 {url}");
    }
    for origin in ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"] {
        let allowed = !cfg!(windows) || origin == "http://tauri.localhost";
        for path in ["/", "/index.html#/overview"] {
            let url = format!("{origin}{path}");
            assert_eq!(local(&url.parse().unwrap()), allowed, "{url}");
        }
        for path in ["src/main.tsx", "index.html?debug", "%2e%2e/private", "__triai_smoke_ready"]
            .into_iter()
            .chain(CHUNKS.iter().map(|(path, _)| *path))
        {
            let url = format!("{origin}/{path}");
            assert!(!local(&url.parse().unwrap()), "意外允许导航到 {url}");
        }
    }
}
