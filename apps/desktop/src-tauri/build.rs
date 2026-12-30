use std::{collections::BTreeSet, env, fs, path::{Component, Path, PathBuf}};

fn inventory(dir: &Path, files: &mut BTreeSet<PathBuf>) {
    assert!(dir.is_dir() && !dir.is_symlink(), "缺少正式资源目录或目录被重定向");
    for entry in fs::read_dir(dir).expect("资源目录不可读") {
        let path = entry.expect("资源条目不可读").path();
        assert!(!path.is_symlink(), "不允许重定向正式资源");
        if path.is_dir() {
            inventory(&path, files);
        } else {
            assert!(path.is_file(), "不允许特殊资源文件");
            files.insert(path);
        }
    }
}

fn assets() {
    let root = Path::new("../dist");
    println!("cargo:rerun-if-changed=../dist");
    let mut files = BTreeSet::new();
    inventory(root, &mut files);
    let mut expected = BTreeSet::from([root.join("index.html"), root.join(".vite/manifest.json")]);
    let html = fs::read_to_string(root.join("index.html"))
        .expect("缺少正式页面。请在 apps/desktop 构建前端后重试");
    let input = fs::read(root.join(".vite/manifest.json")).expect("缺少 Vite 正式清单");
    let manifest: serde_json::Value = serde_json::from_slice(&input).expect("Vite 清单不可读");
    let items = manifest.as_object().expect("Vite 清单格式错误");
    let main = &manifest["index.html"];
    assert_eq!(main["isEntry"], true, "缺少 HTML 入口");
    assert!(items.contains_key("src/App.tsx"), "缺少正式应用入口");
    let mut pending = vec!["index.html"];
    let mut reachable = BTreeSet::new();
    while let Some(key) = pending.pop() {
        if !reachable.insert(key) {
            continue;
        }
        let item = &items[key];
        let lower = key.to_ascii_lowercase();
        assert!(!lower.contains("sample") && !lower.contains("fixture"), "不允许打包样本");
        let mut check = |name: &str, html_ref: bool| {
            let rel = Path::new(name);
            assert!(name.starts_with("assets/") && !name.contains('\\')
                && rel.components().all(|c| matches!(c, Component::Normal(_))), "非法资源路径 {name}");
            let file = root.join(rel);
            assert!(file.is_file() && !file.is_symlink() && file.metadata().unwrap().len()>0,
                    "正式资源缺失或为空 {name}");
            expected.insert(file);
            if key == "index.html" && html_ref {
                assert!(html.contains(&format!("\"./{name}\"")), "入口引用不一致 {name}");
            }
        };
        check(item["file"].as_str().expect("缺少清单文件名"), true);
        for field in ["css","assets","imports","dynamicImports"] {
            if let Some(list) = item.get(field) {
                for entry in list.as_array().expect("资源列表格式错误") {
                    let name = entry.as_str().expect("资源引用格式错误");
                    if matches!(field,"imports"|"dynamicImports") {
                        assert!(items.contains_key(name), "缺少导入项 {name}");
                        pending.push(name);
                    } else {
                        check(name, field == "css");
                        if field == "assets" {
                            for (src, asset) in items {
                                if asset["file"] != name { continue; }
                                match asset["src"].as_str() {
                                    Some("src/pages/documents/render.worker.ts") | Some("src/pages/documents/navigation.worker.ts") => {
                                        assert!(asset["isWorkerEntry"] == true && name.ends_with(".js"));
                                        pending.push(src.as_str());
                                    }
                                    Some("src/pages/documents/engine/markit.wasm") => {
                                        assert!(name.ends_with(".wasm"));
                                        assert_eq!(fs::read(root.join(name)).unwrap(), fs::read("../src/pages/documents/engine/markit.wasm").unwrap());
                                        pending.push(src.as_str());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Vite lists referenced artwork both as an output path and as a source entry.
    for (key, asset) in items {
        if matches!(key.as_str(), "src/ui/brand/delphi.webp" | "src/ui/brand/prophets.webp") {
            assert_eq!(asset["src"], key.as_str());
            let path = asset["file"].as_str().expect("缺少插画文件名");
            assert!(path.ends_with(".webp") && expected.contains(&root.join(path)), "插画未被引用");
            reachable.insert(key.as_str());
        }
    }
    assert_eq!(reachable.len(), items.len(), "存在未从入口引用的模块");
    assert!(files == expected, "正式目录包含清单外资源或缺少资源");

    // Only the test module includes this list. Compare Tauri's decompressed
    // chunks to Vite's actual bytes without reading dist at test runtime.
    // The HTML is checked separately because Tauri injects CSP placeholders.
    let mut fixture = String::from("&[\n");
    for path in &expected {
        let Ok(relative) = path.strip_prefix(root) else { unreachable!() };
        if !relative.starts_with("assets") { continue; }
        let name = relative.to_str().expect("资源名称不是 UTF-8").replace('\\', "/");
        fixture.push_str(&format!(
            "({name:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../dist/\", {name:?})).as_slice()),\n"
        ));
    }
    fixture.push_str("]\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("缺少构建输出目录"));
    fs::write(out.join("embedded_chunks.rs"), fixture).expect("无法生成内嵌资源测试清单");
}

mod brand_icon;

fn main() {
    println!("cargo:rerun-if-env-changed=TRIAI_LOCAL_GRAMMAR_SHA256");
    println!("cargo:rerun-if-env-changed=TRIAI_LOCAL_MODEL_SHA256");
    if let Some(pin) = env::var_os("TRIAI_LOCAL_MODEL_SHA256") {
        assert!(env::var_os("CARGO_FEATURE_LOCAL_GRAMMAR").is_some()
            && pin.to_str().is_some_and(|s| s.len() == 64
                && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))),
            "本地模型仅限带有效摘要的 Linux 自用构建");
    }
    println!("cargo:rerun-if-env-changed=TRIAI_INSTALLED_CLI_SHA256");
    let installed_pins = [
        "TRIAI_INSTALLED_RESOURCES_SHA256",
        "TRIAI_INSTALLED_BOOTSTRAP_SHA256",
        "TRIAI_INSTALLED_DAEMON_SHA256",
        "TRIAI_INSTALLED_READER_SHA256",
    ];
    for key in installed_pins {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let require_pin = |key: &str| {
        assert!(env::var(key).is_ok_and(|pin| pin.len() == 64
            && pin.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))),
            "缺少有效的构建摘要 {key}");
    };
    if env::var_os("TRIAI_INSTALLED_CLI_SHA256").is_some() {
        require_pin("TRIAI_INSTALLED_CLI_SHA256");
    }
    println!("cargo:rerun-if-env-changed=TRIAI_INSTALLED_MODEL_SHA256");
    if env::var_os("TRIAI_INSTALLED_MODEL_SHA256").is_some() {
        assert!(env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some()
            && env::var_os("CARGO_FEATURE_OFFLINE_SMOKE").is_none()
            && env::var_os("CARGO_FEATURE_LOCAL_GRAMMAR").is_none(),
            "安装模型只能绑定完整桌面安装包");
        require_pin("TRIAI_INSTALLED_MODEL_SHA256");
        for key in installed_pins { require_pin(key); }
    }
    if env::var_os("CARGO_FEATURE_LOCAL_GRAMMAR").is_some() {
        assert!(env::var("TARGET").as_deref() == Ok("x86_64-unknown-linux-gnu")
            && env::var_os("CARGO_FEATURE_OFFLINE_SMOKE").is_none()
            && env::var_os("TRIAI_INSTALLED_RESOURCES_SHA256").is_none()
            && env::var_os("TAURI_CONFIG").is_none(),
            "本地语法包仅限 Linux 源码构建");
        require_pin("TRIAI_LOCAL_GRAMMAR_SHA256");
        for key in &installed_pins[1..] {
            require_pin(key);
        }
    } else {
        assert!(env::var_os("TRIAI_LOCAL_GRAMMAR_SHA256").is_none(),
            "发行构建不能使用本地语法包");
        // Standalone hosts have no installation. Never silently turn an
        // incomplete installer build into a selection-only desktop.
        if installed_pins.iter().any(|key| env::var_os(key).is_some()) {
            for key in installed_pins {
                require_pin(key);
            }
        }
    }
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_CUSTOM_PROTOCOL");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_OFFLINE_SMOKE");
    println!("cargo:rustc-check-cfg=cfg(installed_bootstrap)");
    let supported = matches!(
        (env::var("CARGO_CFG_TARGET_OS").unwrap().as_str(),
         env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str()),
        ("linux" | "windows", "x86_64") | ("macos", "aarch64" | "x86_64")
    );
    if supported && env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some()
        && env::var_os("CARGO_FEATURE_OFFLINE_SMOKE").is_none()
    {
        println!("cargo:rustc-cfg=installed_bootstrap");
    }
    if env::var_os("CARGO_FEATURE_CUSTOM_PROTOCOL").is_some() {
        assets();
    }
    println!("cargo:rerun-if-changed=brand_icon.rs");
    brand_icon::generate();
    // Opt application commands into Tauri's ACL. Neither plugins nor a global
    // native API are needed to forward pinned reads and cancellation.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "triai_read", "triai_cancel", "triai_intro_frame", "triai_window", "triai_query_approval", "triai_repository_sync", "triai_repository_task",
        "triai_revoke", "triai_mcp_check",
        "triai_repository_source", "triai_repository_directory", "triai_publication",
        "triai_repository_bindings",
        "triai_acp", "triai_clauses", "triai_model", "triai_remote", "triai_pulls", "triai_browse_source", "triai_atlas", "triai_usages", "triai_changes", "triai_open_source_file", "triai_manifest", "triai_bundle", "triai_setup_pick", "triai_setup_clear",
        "triai_setup_save", "triai_setup_saved", "triai_setup_build",
        "triai_setup_open", "triai_setup_extend",
        "triai_position_source",
        "triai_honey_file",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("无法生成主窗口权限清单");
}
