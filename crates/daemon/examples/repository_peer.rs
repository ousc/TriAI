//! Build separately without the native database. The host test requires an
//! explicit absolute image path and an independently supplied SHA-256.
#[cfg(target_os="linux")]
mod peer{
    use serde_json::json;
    use triai_daemon::{
        protocol::{Error,Request,Response},
        repository_sync::{OP,port::Client},
    };
    include!("../tests/support/repository_client.rs");
}

#[cfg(target_os="linux")]
fn main(){peer::exercise()}

#[cfg(not(target_os="linux"))]
fn main(){panic!("repository management identity requires Linux")}
