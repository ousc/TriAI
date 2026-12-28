//! Separate from public reads and position grants. No path, proof body,
//! package, or caller-supplied file data crosses the WebView boundary.
use crate::service::Bridge;
use serde_json::Value;
use std::sync::Arc;

#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
mod local;
#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
pub(crate) use local::Files;
#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
pub(crate) use local::review::annotate;
#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
pub(crate) use local::symbols::enrich_symbol;
#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
pub(crate) use local::timeline::enrich_trace;
#[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
pub(crate) use local::releases::enrich_history;

#[tauri::command]
pub async fn triai_honey_file(
    webview:tauri::Webview, bridge:tauri::State<'_,Arc<Bridge>>, request:tauri::ipc::Request<'_>,
)->Result<Value,&'static str>{
    #[cfg(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke")))]
    {
        use tauri::Manager;
        let frame=crate::boundary::payload(request.body(),"frame")?.clone();
        let files=Arc::clone(webview.try_state::<Arc<Files>>().ok_or("FORBIDDEN")?.inner());
        files.execute(webview,Arc::clone(bridge.inner()),frame).await
    }
    #[cfg(not(all(target_os="linux",feature="custom-protocol",not(feature="offline-smoke"))))]
    {
        let _=(webview,bridge,request);
        Err("FORBIDDEN")
    }
}
