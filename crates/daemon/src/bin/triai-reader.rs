fn main() {
    // SAFETY: this dedicated executable starts no threads and owns no
    // files, sockets or other resources before entering the worker.
    if let Err(error) = unsafe { triai_daemon::reader::worker() } {
        std::process::exit(match error {
            triai_daemon::protocol::Error::Forbidden => 77,
            triai_daemon::protocol::Error::BadFrame => 65,
            _ => 1,
        });
    }
}
