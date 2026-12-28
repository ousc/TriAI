//! Reuse the real platform service entry, including reader diagnostics and
//! launcher validation. Registering a factory never starts a model process.
#[path = "../../../daemon/src/bin/triai-daemon.rs"]
mod platform;

fn main() {
    if (cfg!(target_os="linux") || std::env::args_os().nth(1).is_none()) && triai_lance_daemon::register().is_err() {
        eprintln!("triAI service: vector backend initialization failed");
        std::process::exit(1);
    }
    platform::main();
}
