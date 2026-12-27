pub fn run(){
    if supervise_owner().is_err() {
        eprintln!("triAI service: invalid desktop owner");
        std::process::exit(1);
    }
    let args:Vec<_>=std::env::args_os().skip(1).collect();
    let result=match args.as_slice(){
        []=>triai_daemon::service::launch(),
        [flag] if flag=="--publish-stdin"=>triai_daemon::service::launch_publisher(),
        [flag,image] if flag=="--tui"=>triai_daemon::service::launch_tui(std::path::Path::new(image)),
        #[cfg(feature="repository-sync")]
        [flag,image] if flag=="--tui-repository"=>triai_daemon::tui::launch_repository(std::path::Path::new(image)),
        #[cfg(feature="repository-sync")]
        [flag,image] if flag=="--desktop-publications"=>triai_daemon::tui::launch_publications(std::path::Path::new(image)),
        _=>Err(triai_daemon::protocol::Error::BadQuery),
    };
    if let Err(e)=result{
        eprintln!("triAI service: {e:?}");
        std::process::exit(1)
    }
}

// Optional one-window service. Monitor the parent process, not the
// short-lived worker thread which launched us. Independently started
// daemons never subscribe to a desktop lifetime.
fn supervise_owner() -> Result<(), ()> {
    use rustix::process::{getppid, pidfd_open, PidfdFlags};
    use std::os::fd::AsRawFd;
    let Some(expected) = std::env::var_os("TRIAI_OWNER_PID") else { return Ok(()) };
    let parent = getppid().ok_or(())?;
    if parent.as_raw_nonzero().get() <= 1 || expected.to_str() != Some(&parent.to_string()) {
        return Err(());
    }
    let owner = pidfd_open(parent, PidfdFlags::empty()).map_err(|_| ())?;
    if getppid() != Some(parent) { return Err(()); }
    std::thread::Builder::new().name("desktop-owner".into()).spawn(move || {
        let mut event = libc::pollfd { fd: owner.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        loop {
            // SAFETY: one initialized pollfd, with owner kept alive for the wait.
            let result = unsafe { libc::poll(&mut event, 1, -1) };
            if result < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            std::process::exit(if result == 1 && event.revents & libc::POLLIN != 0 { 0 } else { 1 });
        }
    }).map_err(|_| ())?;
    Ok(())
}

