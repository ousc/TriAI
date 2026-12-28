//! Registration is inert for installed bundles. The service can invoke the
//! private loader only after verifying the workspace's local-mode consent.
mod backend;
mod installed;

pub use backend::Backend;
#[cfg(all(target_os="linux",target_arch="x86_64"))]
pub use backend::new;

pub fn register()->Result<(),triai_daemon::protocol::Error>{
    use triai_daemon::service::text;
    if let Some(pin)=option_env!("TRIAI_INSTALLED_MODEL_SHA256"){
        return text::register_installed(pin,installed::load)
    }
    #[cfg(all(target_os="linux",target_arch="x86_64"))]
    text::register_vector(std::sync::Arc::new(new()?))?;
    Ok(())
}
