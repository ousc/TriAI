#![cfg_attr(all(not(debug_assertions), not(feature = "offline-smoke")), windows_subsystem = "windows")]

#[cfg(all(not(debug_assertions), not(feature = "custom-protocol")))]
compile_error!("Release builds require the embedded custom-protocol assets.");

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

mod boundary;
#[cfg(installed_bootstrap)]
mod integration;
mod honey_file;
mod lifecycle;
#[cfg(all(target_os = "macos", installed_bootstrap))]
mod macos_install;
#[cfg(all(target_os = "linux", not(feature = "offline-smoke")))]
mod background;
#[cfg(target_os = "linux")]
mod management_fd;
mod origin;
mod policy;
mod repositories;
mod service;
mod setup;
#[cfg(feature = "offline-smoke")]
mod offline_smoke;
#[cfg(all(test, feature = "custom-protocol"))]
mod embedded_assets;

fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

fn local(url: &tauri::Url) -> bool {
    origin::allows(origin::MAIN, url)
}

fn first_launch(packaged: bool, bound: bool, configured: impl Fn(&str) -> bool) -> bool {
    // Even an empty, invalid or partially configured launch must never fall
    // back to the folder picker after a reader or management failure.
    packaged && !bound && !service::unsupported_grant(&configured)
        && !["TRIAI_STORE", "TRIAI_WORKSPACE", "TRIAI_REPOSITORY_SYNC_FD"]
            .into_iter().any(configured)
}

fn setup_capability(build_enabled: bool, open_enabled: bool, published_only: bool) -> Option<String> {
    let mut capability: serde_json::Value =
        serde_json::from_str(include_str!("setup-capability.json")).ok()?;
    capability.get_mut("permissions")?.as_array_mut()?.retain(|permission| {
        if published_only {
            return permission == "allow-triai-setup-saved";
        }
        match permission.as_str() {
            Some("allow-triai-setup-build") => build_enabled && !open_enabled,
            Some("allow-triai-setup-open") => open_enabled && !build_enabled,
            Some("allow-triai-setup-pick" | "allow-triai-setup-clear" |
                 "allow-triai-setup-save" | "allow-triai-setup-saved") => true,
            _ => false,
        }
    });
    Some(capability.to_string())
}

fn main() {
    #[cfg(all(target_os = "macos", installed_bootstrap))]
    if macos_install::show_location_warning() {
        std::process::exit(1);
    }
    #[cfg(target_os = "linux")]
    if management_fd::protect_inherited().is_err() {
        eprintln!("triAI 无法隔离仓库管理连接");
        std::process::exit(1);
    }
    let bridge = std::sync::Arc::new(service::Bridge::default());
    let setup_allowed = first_launch(
        // Windows can persist a selection. Index creation and store access
        // require independent native capabilities below.
        cfg!(all(any(unix, all(windows, target_arch = "x86_64")),
            feature = "custom-protocol", not(feature = "offline-smoke"))),
        bridge.grant().is_some(), |key| std::env::var_os(key).is_some(),
    );
    let session = std::sync::Arc::new(setup::Session::new(setup_allowed));
    let exiting_session = session.clone();
    let exiting = bridge.clone();
    let repositories = std::sync::Arc::new(repositories::Repositories::inherited(bridge.grant()));
    let exiting_repositories = repositories.clone();
    let result = tauri::Builder::default()
        .manage(bridge.clone())
        .manage(repositories.clone())
        .manage(session.clone())
        .invoke_handler(tauri::generate_handler![
            boundary::triai_read, boundary::triai_cancel, repositories::triai_repository_sync,
            boundary::triai_revoke,
            boundary::triai_mcp_check,
            repositories::triai_repository_task,
            repositories::triai_repository_source,
            repositories::triai_repository_directory,
            repositories::triai_repository_bindings,
            repositories::triai_publication,
            setup::triai_setup_pick, setup::triai_setup_clear,
            setup::triai_setup_save, setup::triai_setup_saved, setup::triai_setup_build,
            setup::triai_setup_open,
            boundary::triai_position_source,
            honey_file::triai_honey_file,
        ])
        .setup(move |app| {
            // Keep this capability outside Tauri's automatically loaded directory.
            if repositories.granted(bridge.grant()).is_some()
                && app.add_capability(include_str!("repositories-capability.json")).is_err()
            {
                repositories.disconnect();
            }
            #[cfg(installed_bootstrap)]
            repositories.bind(&bridge, || app.add_capability(include_str!("repositories-capability.json")).is_ok());
            let grant = bridge.grant();
            let repository = repositories.granted(grant);
            let setup_window = setup_allowed && grant.is_none() && repository.is_none();
            #[cfg(installed_bootstrap)]
            if setup_window && std::env::var_os("TRIAI_INITIAL_HOST").is_none() {
                if let (Ok(resources), Ok(data)) = (app.path().resource_dir(), app.path().app_data_dir()) {
                    setup::install_roots(resources, data);
                }
            }
            let setup::Startup { build: build_enabled, open: open_enabled, published_only, issue } = if setup_window {
                setup::startup(|| app.path().app_config_dir().ok())
            } else { setup::Startup::default() };
            if published_only || (open_enabled && cfg!(all(installed_bootstrap, any(target_os = "macos", windows)))) {
                session.require_publication();
            }
            // A diagnostic window has no picker, selection or producer permissions.
            let setup_enabled = setup_window && issue.is_none() && setup_capability(build_enabled, open_enabled, published_only)
                .is_some_and(|acl| app.add_capability(acl.as_str()).is_ok());
            #[cfg(installed_bootstrap)]
            if setup_enabled && (build_enabled || open_enabled) && integration::enabled() {
                app.add_capability(include_str!("integration-capability.json"))?;
            }
            if !setup_enabled {
                session.close();
            }
            if boundary::REVOKE_ENABLED && (grant.is_some() || (setup_enabled && (build_enabled || open_enabled))) {
                app.add_capability(include_str!("revoke-capability.json"))?;
            }
            #[cfg(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64")))]
            let position_acl = setup_enabled && open_enabled && setup::source_enabled()
                && app.add_capability(include_str!("position-capability.json")).is_ok();
            #[cfg(not(any(installed_bootstrap, all(target_os = "linux", target_arch = "x86_64"))))]
            let position_acl = false;
            let position_acl = if position_acl && setup::archive_enabled() {
                boundary::PositionAcl::Archive
            } else {
                boundary::PositionAcl::new(position_acl, setup::call_enabled())
            };
            app.manage(position_acl);
            let source = repositories.source_enabled(grant)
                && app.add_capability(include_str!("source-capability.json")).is_ok();
            let directory = repositories.directory_enabled(grant)
                && app.add_capability(include_str!("directory-capability.json")).is_ok();
            let publications = repositories.publications_enabled(grant)
                && app.add_capability(include_str!("publication-capability.json")).is_ok();
            let bindings = repositories.bindings_enabled(grant)
                && app.add_capability(include_str!("bindings-capability.json")).is_ok();
            let bootstrap = boundary::initialization(grant, repository, source, directory, publications, bindings);
            #[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
            let bootstrap = bootstrap.map(|mut script|{
                if let Some(files)=honey_file::Files::configured(&bridge) {
                    let initializer=files.script();
                    if app.add_capability(include_str!("honey-file-capability.json")).is_ok()
                        && app.manage(std::sync::Arc::new(files)) {
                        script.push_str(&initializer);
                    }
                }
                script
            });
            let window = WebviewWindowBuilder::new(app, origin::MAIN, WebviewUrl::App("index.html".into()))
                .title("triAI · 代码知识库")
                .inner_size(1280.0, 820.0)
                .min_inner_size(820.0, 560.0)
                .initialization_script(include_str!("startup.js"));
            let window = match bootstrap {
                Some(script) => window.initialization_script(&script),
                None if setup_enabled || issue.is_some() => {
                    let loading = session.clone();
                    let reader = bridge.clone();
                    let management = repositories.clone();
                    let script = include_str!("setup-bridge.js").replace(
                        "'ok'/*SETUP_ISSUE*/", &serde_json::json!(issue.unwrap_or("ok")).to_string(),
                    ).replace(
                        "false/*PUBLISHED_ONLY*/", if published_only { "true" } else { "false" },
                    ).replace(
                        "false/*BUILD_ENABLED*/", if build_enabled { "true" } else { "false" },
                    ).replace(
                        "false/*OPEN_ENABLED*/", if open_enabled { "true" } else { "false" },
                    ).replace(
                        "false/*FRESH_SELECTION*/",
                        if build_enabled && std::env::var_os("TRIAI_INITIAL_HOST").is_none() { "true" } else { "false" },
                    ).replace(
                        "false/*API_BINDING*/",
                        if build_enabled && setup::api_binding_enabled() { "true" } else { "false" },
                    );
                    window.initialization_script(&script)
                        .on_page_load(move |window, page| {
                            if matches!(page.event(), tauri::webview::PageLoadEvent::Started) {
                                loading.reset();
                            } else if matches!(page.event(), tauri::webview::PageLoadEvent::Finished)
                                && loading.reader_ready() && reader.grant().is_some()
                            {
                                if window.label() == origin::MAIN && window.url().is_ok_and(|url| local(&url)) {
                                    let position = boundary::position_allowed(position_acl, &reader);
                                    let grant = reader.grant();
                                    if let Some(script) = boundary::reader_script(grant, position, management.granted(grant)) {
                                        let _ = window.eval(&script);
                                    }
                                }
                            }
                        })
                }
                None => window,
            };
            #[cfg(target_os = "linux")]
            let window = if repository.is_some() {
                let binding = repositories.clone();
                let reader = bridge.clone();
                window.on_page_load(move |window, page| {
                    // Initialization scripts run again on reload. Never let a
                    // previous page's grant appear live on the new document.
                    if matches!(page.event(), tauri::webview::PageLoadEvent::Finished)
                        && binding.granted(reader.grant()).is_none()
                    {
                        repositories::notify_retired(&window);
                    }
                })
            } else { window };
            #[cfg(feature = "offline-smoke")]
            let window = {
                let probe = offline_smoke::Probe::install(app)?;
                window.initialization_script(offline_smoke::script(false))
                    .on_navigation(move |url| probe.navigation(false, url))
            };
            #[cfg(not(feature = "offline-smoke"))]
            let window = window.on_navigation(local);
            let main_window = window.build()?;
            if setup_enabled {
                #[cfg(all(target_os = "linux", not(feature = "offline-smoke")))]
                if std::env::var_os("TRIAI_INITIAL_HOST").is_none() {
                    let _ = background::install(app, &main_window, session.clone());
                }
                main_window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Destroyed) {
                        session.close();
                    }
                });
            }
            lifecycle::attach(&main_window, bridge.clone(), repositories.clone());
            #[cfg(target_os = "linux")]
            if repository.is_some() {
                repositories.watch(&main_window);
            }
            Ok(())
        })
        .build(app_context())
        .map(|app| app.run(move |_, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                exiting_session.close();
                exiting_repositories.disconnect();
                exiting.disconnect();
            }
        }));
    if result.is_err() {
        #[cfg(debug_assertions)]
        eprintln!("triAI startup failed");
        #[cfg(not(feature = "offline-smoke"))]
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("triAI 无法启动")
            .set_description("无法创建本地窗口。请检查系统 WebView 和安装文件。")
            .show();
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_build_requires_a_configured_host() {
        for (build, open) in [(false, false), (true, false), (false, true), (true, true)] {
            let acl: serde_json::Value =
                serde_json::from_str(&setup_capability(build, open, false).unwrap()).unwrap();
            let permissions = acl["permissions"].as_array().unwrap();
            let can_build = build && !open;
            let can_open = open && !build;
            assert_eq!(permissions.len(), if can_build || can_open { 5 } else { 4 });
            assert_eq!(permissions.iter().any(|p| p == "allow-triai-setup-build"), can_build);
            assert_eq!(permissions.iter().any(|p| p == "allow-triai-setup-open"), can_open);
            let summary: serde_json::Value =
                serde_json::from_str(&setup_capability(build, open, true).unwrap()).unwrap();
            assert_eq!(summary["permissions"], serde_json::json!(["allow-triai-setup-saved"]));
        }
    }

    #[test]
    fn setup_only_for_a_fresh_unconfigured_production_launch() {
        assert!(first_launch(true, false, |_| false));
        assert!(!first_launch(false, false, |_| false));
        assert!(!first_launch(true, true, |_| false));
        for key in ["TRIAI_STORE", "TRIAI_WORKSPACE", "TRIAI_REPOSITORY_SYNC_FD"] {
            assert!(!first_launch(true, false, |present| present == key));
        }
    }

    #[test]
    fn restrict_navigation_to_the_selected_mode() {
        for url in ["https://example.com/", "http://localhost:5173/", "file:///tmp/index.html",
                    "http://tauri.localhost.evil.invalid", "http://user@127.0.0.1:5173"] {
            assert!(!local(&url.parse().unwrap()), "{url}");
        }
        for url in ["tauri://localhost/index.html","http://tauri.localhost/index.html"] {
            assert_eq!(local(&url.parse().unwrap()),cfg!(feature="custom-protocol")
                && (!cfg!(windows) || url.starts_with("http://")));
        }
        assert_eq!(local(&"http://127.0.0.1:5173/".parse().unwrap()),!cfg!(feature="custom-protocol"));
    }
}
