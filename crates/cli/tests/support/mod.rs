use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};
use triai_daemon::{
    instance::Instance,
    protocol::{Request, Response},
    transport::accept,
};

pub struct Endpoint {
    pub root: PathBuf,
    thread: Option<thread::JoinHandle<()>>,
}
impl Endpoint {
    pub fn serve(
        turns: usize,
        mut reply: impl FnMut(Request) -> Response + Send + 'static,
    ) -> Self {
        Self::serve_stream(turns,move|peer|{
            let (mut input, mut output)=accept(peer.try_clone().unwrap(),peer,true,|_|{}).unwrap();
            let request=input.receive().unwrap();
            output.respond(&reply(request)).unwrap();
        })
    }
    pub fn serve_stream(turns:usize,mut handle:impl FnMut(std::os::unix::net::UnixStream)+Send+'static)->Self{
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let root = std::env::temp_dir().join(format!(
            "tri-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let instance = Instance::acquire(&root).unwrap();
        instance.set_nonblocking(true).unwrap();
        let thread = thread::spawn(move || {
            for _ in 0..turns {
                let deadline = Instant::now() + Duration::from_secs(10);
                let peer = loop {
                    match instance.accept() {
                        Ok(p) => break p.into_stream(),
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => panic!("accept failed: {e}"),
                    }
                };
                peer.set_nonblocking(false).unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                handle(peer);
            }
        });
        Self {
            root,
            thread: Some(thread),
        }
    }
    pub fn finish(mut self) {
        self.thread.take().unwrap().join().unwrap()
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}
