//! Keep the owner of an installed local service alive only while the shell
//! offers a way back. External connections keep their normal close semantics.
use std::sync::{Arc, Mutex};
use gio::glib::{Variant, variant::ToVariant};
use tauri::{Manager, WebviewWindow, tray::TrayIconBuilder};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";

// Some shells run a watcher without a panel. Only minimize when there is
// a registered host to display our menu. Time out to ordinary close.
fn has_panel(bus: &Mutex<Option<gio::DBusConnection>>) -> bool {
    let Some(connection) = bus.lock().ok().and_then(|b| b.clone()) else { return false };
    connection.call_sync(
        Some(WATCHER), "/StatusNotifierWatcher", "org.freedesktop.DBus.Properties",
        "Get", Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
        None, gio::DBusCallFlags::NO_AUTO_START, 200, gio::Cancellable::NONE,
    ).ok().and_then(|result| result.get::<(Variant,)>())
        .and_then(|(value,)| value.get::<bool>()) == Some(true)
}

fn show(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window(crate::origin::MAIN) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn install(
    app: &tauri::App,
    window: &WebviewWindow,
    session: Arc<crate::setup::Session>,
) -> tauri::Result<()> {
    // libappindicator-sys panics on first use without an installed provider.
    let available = ["/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/usr/lib"].iter().any(|dir| {
        ["libayatana-appindicator3.so.1", "libappindicator3.so.1"].iter()
            .any(|name| std::path::Path::new(dir).join(name).is_file())
    });
    if !available || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        return Ok(());
    }
    let Some(icon) = app.default_window_icon() else { return Ok(()) };
    let menu = tauri::menu::MenuBuilder::new(app)
        .text("restore", "打开 triAI")
        .separator()
        .text("stop", "退出并停止服务")
        .build()?;
    TrayIconBuilder::with_id("local-service")
        .menu(&menu)
        .icon(icon.clone())
        .tooltip("triAI")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "restore" => show(app),
            "stop" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    let visible = Arc::new(Mutex::new(None));
    let up = visible.clone();
    let down = visible.clone();
    let watch = gio::bus_watch_name(
        gio::BusType::Session,
        WATCHER,
        gio::BusNameWatcherFlags::NONE,
        move |connection, _, _| {
            if let Ok(mut bus) = up.lock() { *bus = Some(connection); }
        },
        move |_, _| {
            if let Ok(mut bus) = down.lock() { *bus = None; }
        },
    );
    let watch = std::sync::Mutex::new(Some(watch));
    let handle = app.handle().clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. }
            if session.reader_ready() && has_panel(&visible) =>
        {
            if let Some(main) = handle.get_webview_window(crate::origin::MAIN) {
                // A panel can unregister our item while the watcher stays
                // alive. Keep the window reachable via the task switcher.
                if main.minimize().is_ok() {
                    api.prevent_close();
                }
            }
        }
        tauri::WindowEvent::Destroyed => {
            if let Some(id) = watch.lock().unwrap_or_else(|e| e.into_inner()).take() {
                gio::bus_unwatch_name(id);
            }
        }
        _ => {}
    });
    Ok(())
}
