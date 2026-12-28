//! A single-use read-only worker. The trusted host supplies a validated
//! catalog snapshot through a private pipe. No repository paths, object
//! fetchers, credentials, model providers or database handles cross the pipe.
use crate::protocol::{Error, Permission, Scope, VERSION};
use serde::{Deserialize, Serialize};
#[cfg(all(not(windows), any(not(target_os = "macos"), feature = "native")))]
use std::io::Read;
#[cfg(not(any(windows, target_os = "macos")))]
use std::io::Write;
use std::path::Path;
#[cfg(not(any(windows, target_os = "macos")))]
use std::process::{Command, Stdio};
use triai_core::{
    honey,
    interpreter::EvalError,
    package::{Approval, Identity, Nat, ObjectId, Package, Row, Source},
    plan::Plan,
    query::{self, BoundQuery},
    session::Grant,
};
use triai_store::catalog::{self, Catalog, ReadLease};

pub(crate) mod wire;
#[cfg(any(windows, target_os = "macos"))]
mod request;

const MAX_TRANSFER: u64 = 64 * 1024 * 1024;

#[cfg(any(target_os = "macos", windows))]
const READY: &[u8] = b"TRIAI-READER/1\n";

// The installed executable must already be trusted. This signal only orders
// the snapshot transfer after confinement, it does not authenticate a binary.
#[cfg(all(target_os = "macos", feature = "native"))]
fn await_reader(pipe: &mut std::fs::File, check: impl Fn() -> Result<(), Error>) -> Result<(), Error> {
    use std::{os::fd::AsRawFd, time::{Duration, Instant}};
    let mut fd = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let deadline = Instant::now() + Duration::from_secs(5);
    for &expected in READY {
        loop {
            check()?;
            if Instant::now() >= deadline {
                return Err(Error::Forbidden);
            }
            // SAFETY: one live pollfd with an exclusively borrowed pipe.
            let result = unsafe { libc::poll(&mut fd, 1, 20) };
            if result == 0 || (result < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted) {
                continue;
            }
            if result < 0 || fd.revents != libc::POLLIN {
                return Err(Error::Forbidden);
            }
            let mut byte = [0];
            pipe.read_exact(&mut byte).map_err(|_| Error::Forbidden)?;
            if byte[0] != expected {
                return Err(Error::Forbidden);
            }
            break;
        }
    }
    check()
}

fn public_relation(name: &str) -> bool {
    matches!(name.as_bytes(), [b'R', b'0'..=b'9', b'0'..=b'9'])
        && ("R01"..="R85").contains(&name)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Operation {
    Ask(String),
    Wire { request: crate::protocol::Request, after:Option<Vec<Nat>> },
    Explain { relation: String, args: Vec<Nat> },
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub enum Reply {
    Member(bool),
    Wire { value:serde_json::Value,next:Option<Vec<Nat>>,issued:Vec<(String,String,Vec<Nat>)> },
    Honey(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Comparison {
    // A digest can request a comparison but cannot supply a membership bit.
    previous: Option<[u8; 32]>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    protocol: u16,
    workspace: String,
    release: String,
    rules: String,
    operation: Operation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    comparison: Option<Comparison>,
    budget: usize,
    ids: Vec<Nat>,
    rows: Vec<Row>,
    dictionary: Vec<Identity>,
    objects: Vec<(ObjectId, Vec<u8>)>,
    sources: Vec<Source>,
    approvals: Vec<Approval>,
}

fn map_store(e: catalog::Error) -> Error {
    match e {
        catalog::Error::NoRelease => Error::NoRelease,
        catalog::Error::Denied => Error::Forbidden,
        catalog::Error::Expired => Error::Timeout,
        _ => Error::Internal,
    }
}

// The standalone Darwin reader links the protocol but cannot dispatch jobs.
#[cfg_attr(all(target_os = "macos", not(feature = "native")), allow(dead_code))]
pub struct Job<'a> {
    input: Input,
    lease: &'a ReadLease,
    #[cfg(windows)]
    worker: Option<WindowsReader>,
}

impl<'a> Job<'a> {
    pub fn prepare(
        store: &impl Catalog,
        grant: &Grant,
        lease: &'a ReadLease,
        scope: &Scope<'_>,
        operation: Operation,
        budget: usize,
    ) -> Result<Self, Error> {
        Self::prepare_checked(store,grant,lease,scope,operation,budget,|_|true)
    }
    pub fn prepare_checked(store:&impl Catalog,grant:&Grant,lease:&'a ReadLease,scope:&Scope<'_>,
        operation:Operation,budget:usize,approved:impl FnOnce(&Package)->bool)->Result<Self,Error>{
        Self::prepare_with_read(grant,lease,scope,operation,budget,approved,||store.read(grant,lease))
    }
    pub(crate) fn prepare_with_read(grant:&Grant,lease:&'a ReadLease,scope:&Scope<'_>,
        operation:Operation,budget:usize,approved:impl FnOnce(&Package)->bool,
        read:impl FnOnce()->catalog::Result<Package>)->Result<Self,Error>{
        let replay = matches!(operation, Operation::Explain { .. });
        if scope.workspace.trim().is_empty()
            || !scope.permissions.contains(&Permission::Read)
            || (replay && !scope.permissions.contains(&Permission::Replay))
        {
            return Err(Error::Forbidden);
        }
        let revision = lease.revision(grant).map_err(map_store)?;
        if revision.rules != "triai/1" {
            return Err(Error::BadProtocol);
        }
        // Reject unsupported envelopes before reading the catalog. The
        // worker independently validates the wire after entering isolation.
        static PLAN: std::sync::LazyLock<Result<Plan,String>> =
            std::sync::LazyLock::new(Plan::embedded);
        let plan=PLAN.as_ref().map_err(|_|Error::Internal)?;
        match &operation {
            Operation::Wire {request,after} =>
                wire::validate(scope.workspace,&revision.id,request,after.as_deref(),plan)?,
            Operation::Explain {relation,args} if !public_relation(relation) || plan.rule(relation).is_none()
                || plan.arity(relation)!=Some(args.len()) => return Err(Error::BadQuery),
            _ => ()
        }
        let mut package = read().map_err(map_store)?;
        if package.release != revision.id || package.schema != revision.rules {
            return Err(Error::NoRelease);
        }
        if !approved(&package){return Err(Error::Forbidden)}
        if !replay {
            package.sources.clear();
            package.objects.clear();
            package.approvals.clear();
            if !matches!(&operation,Operation::Wire{request,..} if request.op=="search"){package.dictionary.clear();}
        }
        let input = Input {
            protocol: VERSION,
            workspace: scope.workspace.into(),
            release: package.release,
            rules: package.schema,
            operation,
            comparison: None,
            budget,
            ids: package.ids,
            rows: package.rows,
            dictionary: package.dictionary,
            objects: package.objects,
            sources: package.sources,
            approvals: package.approvals,
        };
        Ok(Self {
            input, lease,
            #[cfg(windows)]
            worker: None,
        })
    }

    #[cfg(all(feature = "native", any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))
    )))]
    pub(crate) fn run_local(self, grant: &Grant, check: impl Fn() -> Result<(), Error>) -> Result<Reply, Error> {
        check()?;
        self.lease.revision(grant).map_err(map_store)?;
        let reply = evaluate(self.input)?;
        self.lease.revision(grant).map_err(map_store)?;
        check()?;
        Ok(reply)
    }

    #[cfg(all(feature = "native", any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "macos", any(target_arch = "x86_64", target_arch = "aarch64"))
    )))]
    pub(crate) fn compare_membership(mut self, previous: Option<[u8; 32]>) -> Self {
        self.input.comparison = Some(Comparison { previous });
        self
    }

    /// The executable path is a host installation setting. It is not a
    /// request parameter. Do not pass an untrusted program to this function.
    pub fn run(self, installed_worker: &Path, grant: &Grant) -> Result<Reply, Error> {
        self.run_checked(installed_worker,grant,||Ok(()))
    }

    // Never let a platform requiring an authenticated launcher fall back to
    // a bare Command, even if the host-side readiness gate changes later.
    #[cfg(all(target_os = "macos", not(feature = "native")))]
    pub fn run_checked(self, _: &Path, _: &Grant, _: impl Fn() -> Result<(), Error>) -> Result<Reply, Error> {
        Err(Error::Forbidden)
    }

    /// The dedicated host must already have excluded concurrent inheritance
    /// during restricted startup. Query callbacks cannot attest to that.
    /// Consuming the guard binds exactly one prepared request to the worker.
    #[cfg(windows)]
    pub fn with_windows_reader(mut self, worker: WindowsReader, grant: &Grant) -> Result<Self, Error> {
        self.lease.revision(grant).map_err(map_store)?;
        if self.worker.is_some() {
            return Err(Error::Forbidden);
        }
        self.worker = Some(worker);
        Ok(self)
    }

    #[cfg(windows)]
    pub fn run_checked(mut self, installed_worker: &Path, grant: &Grant,
                       check: impl Fn() -> Result<(), Error>) -> Result<Reply, Error> {
        check()?;
        self.lease.revision(grant).map_err(map_store)?;
        let worker = match self.worker.take() {
            Some(worker) => worker,
            None => WindowsReader::start(|| {
                check()?;
                self.lease.revision(grant).map(|_| ()).map_err(map_store)
            })?,
        };
        worker.run(installed_worker, self, grant, check)
    }

    #[cfg(not(any(windows, all(target_os = "macos", not(feature = "native")))))]
    pub fn run_checked(self,installed_worker:&Path,grant:&Grant,check:impl Fn()->Result<(),Error>)->Result<Reply,Error>{
        self.lease.revision(grant).map_err(map_store)?;
        check()?;
        if !installed_worker.is_absolute() {
            return Err(Error::Forbidden);
        }
        #[cfg(target_os = "macos")]
        let bytes = {
            let authorized = || {
                check()?;
                self.lease.revision(grant).map(|_| ()).map_err(map_store)
            };
            let data = request::encode(&self.input, &authorized)?;
            macos::authenticated_reader(installed_worker, authorized)?.exchange(&data)?
        };
        #[cfg(not(target_os = "macos"))]
        let bytes = self.exchange_stdio(installed_worker, grant, &check)?;
        self.lease.revision(grant).map_err(map_store)?;
        check()?;
        let reply=serde_json::from_slice::<Result<Reply, Error>>(&bytes).map_err(|_| Error::BadFrame)??;
        match (&self.input.operation,&reply) {
            (Operation::Ask(_),Reply::Member(_)) | (Operation::Explain{..},Reply::Honey(_)) => (),
            (Operation::Wire{..},Reply::Wire{value,..}) if value["workspace"]==self.input.workspace &&
                value["release"]==self.input.release => (),
            _ => return Err(Error::BadFrame),
        }
        self.lease.revision(grant).map_err(map_store)?;
        check()?;
        Ok(reply)
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn exchange_stdio(&self, installed_worker: &Path, grant: &Grant,
                      check: &impl Fn() -> Result<(), Error>) -> Result<Vec<u8>, Error> {
        let mut child = Command::new(installed_worker)
            .env_clear()
            .current_dir(std::path::MAIN_SEPARATOR_STR)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Internal)?;
        let input=child.stdin.take().ok_or(Error::Internal)?;
        let output=child.stdout.take().ok_or(Error::Internal)?;
        std::thread::scope(|threads| {
            let write=threads.spawn(||{
                let mut pipe=std::io::BufWriter::new(input);
                serde_json::to_writer(&mut pipe,&self.input).map_err(|_|Error::Internal)?;
                pipe.flush().map_err(|_|Error::Internal)
            });
            let read=threads.spawn(||{
                let mut bytes=Vec::new();
                output.take(MAX_TRANSFER+1).read_to_end(&mut bytes).map_err(|_|Error::Internal)?;
                Ok::<_,Error>(bytes)
            });
            let status=loop{
                if let Err(e)=check().and_then(|_|self.lease.revision(grant).map(|_|()).map_err(map_store)){
                    let _=child.kill();
                    let _=child.wait();
                    return Err(e)
                }
                match child.try_wait(){
                    Ok(Some(s))=>break s,
                    Ok(None)=>std::thread::sleep(std::time::Duration::from_millis(3)),
                    Err(_)=>{let _=child.kill();let _=child.wait();return Err(Error::Internal)}
                }
            };
            if !status.success(){
                // Never relay child stderr, paths, host environment or payloads.
                // 77 means isolation failed, 65 means malformed input. A
                // missing dynamic runtime may exit 127 before main runs.
                eprintln!("triAI isolated reader exited with {status}");
                return Err(match status.code(){
                    Some(77)=>Error::Forbidden,
                    Some(65)=>Error::BadFrame,
                    _=>Error::Internal
                })
            }
            write.join().map_err(|_|Error::Internal)??;
            let bytes=read.join().map_err(|_|Error::Internal)??;
            if bytes.len() as u64>MAX_TRANSFER{return Err(Error::Internal)}
            Ok(bytes)
        })
    }
}

fn evaluate(input: Input) -> Result<Reply, Error> {
    if input.protocol != VERSION || input.rules != "triai/1" {
        return Err(Error::BadProtocol);
    }
    if input.release.trim().is_empty() || input.workspace.trim().is_empty() {
        return Err(Error::BadQuery);
    }
    if !matches!(&input.operation, Operation::Explain { .. }) {
        let search=matches!(&input.operation,Operation::Wire{request,..} if request.op=="search");
        if !input.sources.is_empty() || !input.approvals.is_empty() || !input.objects.is_empty()
            || (!search && !input.dictionary.is_empty()) {
            return Err(Error::Forbidden);
        }
    }
    // A projection of an already validated package, not an import. The
    // parent chain stays in the publishing catalog and is never rewritten.
    let package = Package {
        schema: input.rules,
        release: input.release,
        parent: None,
        ids: input.ids,
        rows: input.rows,
        dictionary: input.dictionary,
        objects: input.objects,
        sources: input.sources,
        approvals: input.approvals,
    };
    if let Some(comparison) = input.comparison {
        let Operation::Wire { request, after: None } = input.operation else {
            return Err(Error::BadQuery);
        };
        return wire::membership(&input.workspace, &package, &request, input.budget, comparison.previous);
    }
    match input.operation {
        Operation::Wire{request,after}=>wire::evaluate(&input.workspace,&package,&request,after.as_deref(),input.budget),
        Operation::Ask(expression) => {
            let plan = Plan::embedded().map_err(|_| Error::Internal)?;
            BoundQuery::new(&package.release, Some(&package), &plan, input.budget)
                .and_then(|bound| bound.ask(&expression))
                .map(Reply::Member)
                .map_err(|e| match e {
                    query::Error::NoRelease => Error::NoRelease,
                    query::Error::BadQuery => Error::BadQuery,
                    query::Error::Evaluation(EvalError::Budget) => Error::Timeout,
                    _ => Error::InvalidBase,
                })
        }
        Operation::Explain { relation, args } => {
            if !public_relation(&relation) {
                return Err(Error::BadQuery);
            }
            let proof =
                honey::explain(&package, &relation, &args, input.budget).map_err(|e| match e {
                    honey::Error::Evaluation(EvalError::Budget) => Error::Timeout,
                    honey::Error::BadSource => Error::BadSource,
                    _ => Error::BadQuery,
                })?;
            let bytes = proof.encode().map_err(|_| Error::Internal)?;
            String::from_utf8(bytes)
                .map(Reply::Honey)
                .map_err(|_| Error::Internal)
        }
    }
}

/// Called only by the dedicated single-threaded worker binary. Unsupported
/// platforms and kernels must fail closed before any input is read.
///
/// # Safety
/// The process must have no other threads and no live descriptor owners
/// other than the stdin/stdout pipes. The worker closes every other fd and
/// permanently restricts the process before reading the first byte.
pub unsafe fn worker() -> Result<(), Error> {
    #[cfg(target_os = "macos")]
    return macos::worker();
    #[cfg(windows)]
    return windows::worker();
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        isolate()?;
        stream_worker()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn stream_worker() -> Result<(), Error> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .take(MAX_TRANSFER + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::BadFrame)?;
    if bytes.len() as u64 > MAX_TRANSFER {
        return Err(Error::BadFrame);
    }
    let result = serde_json::from_slice::<Input>(&bytes)
        .map_err(|_| Error::BadFrame)
        .and_then(evaluate);
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &result).map_err(|_| Error::Internal)?;
    out.flush().map_err(|_| Error::Internal)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{WindowsReader, start_windows_reader};


#[cfg(target_os = "macos")]
mod macos;

/// Check the installed signed pair without opening a store or sending any
/// request. The reader reports BadFrame on EOF after its isolation handshake.
#[cfg(all(target_os = "macos", feature = "native"))]
pub fn verify_installed_pair() -> Result<(), Error> {
    let reader = std::env::current_exe().map_err(|_| Error::Forbidden)?
        .with_file_name("triai-reader");
    macos::authenticated_reader(&reader, || Ok(()))?.verify_eof()
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))))]
fn isolate() -> Result<(), Error> {
    Err(Error::Forbidden)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn isolate() -> Result<(), Error> {
    // Linux classic BPF on struct seccomp_data. Verify the ABI before the
    // syscall number. Reject everything outside the explicit allowlist.
    // read(0) and write(1) are permitted. Reject redirected files and sockets
    // before the first read. The host uses two unidirectional pipes.
    for (fd, access) in [(0,libc::O_RDONLY),(1,libc::O_WRONLY)] {
        let mut stat=std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: fstat initializes stat on success. F_GETFL takes no third argument.
        let pipe=unsafe {
            libc::fstat(fd,stat.as_mut_ptr())==0
                && stat.assume_init().st_mode & libc::S_IFMT == libc::S_IFIFO
                && libc::fcntl(fd,libc::F_GETFL) & libc::O_ACCMODE == access
        };
        if !pipe { return Err(Error::Forbidden); }
    }
    const LOAD: u16 = 0x20;
    const EQ: u16 = 0x15;
    const RET: u16 = 0x06;
    let instruction = |code, jt, jf, k| libc::sock_filter { code, jt, jf, k };
    let deny = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
    let mut filter = vec![
        instruction(LOAD, 0, 0, 4),
        instruction(EQ, 1, 0, 0xc000003e),
        instruction(RET, 0, 0, deny),
        instruction(LOAD, 0, 0, 0),
    ];
    for (call, fd) in [(libc::SYS_read, 0), (libc::SYS_write, 1)] {
        filter.extend([
            instruction(EQ, 0, 4, call as u32),
            instruction(LOAD, 0, 0, 16),
            instruction(EQ, 0, 1, fd),
            instruction(RET, 0, 0, libc::SECCOMP_RET_ALLOW),
            instruction(RET, 0, 0, deny),
        ]);
    }
    for call in [
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_rt_sigreturn,
        libc::SYS_rt_sigprocmask,
        libc::SYS_sigaltstack,
        libc::SYS_getrandom,
        libc::SYS_futex,
        libc::SYS_clock_gettime,
        libc::SYS_brk,
        libc::SYS_mmap,
        libc::SYS_mprotect,
        libc::SYS_mremap,
        libc::SYS_munmap,
        libc::SYS_madvise,
        libc::SYS_close,
    ] {
        filter.push(instruction(EQ, 0, 1, call as u32));
        filter.push(instruction(RET, 0, 0, libc::SECCOMP_RET_ALLOW));
    }
    filter.push(instruction(RET, 0, 0, deny));
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: No file or socket is borrowed by the worker at this point.
    // Only the two host pipes survive. The kernel copies the in-bounds
    // program during seccomp(), before either stack value is dropped.
    let installed = unsafe {
        libc::syscall(libc::SYS_close_range, 2u32, u32::MAX, 0u32) == 0
            && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                libc::SECCOMP_FILTER_FLAG_TSYNC,
                &program,
            ) == 0
    };
    if !installed {
        return Err(Error::Forbidden);
    }
    // Fail closed if either opening a local file or creating a network socket
    // escapes the filter. No outbound connection or persistent write occurs.
    for result in [
        std::fs::File::open("/dev/null"),
        std::fs::OpenOptions::new().write(true).open("/dev/null"),
    ] {
        if !matches!(result,Err(e) if e.raw_os_error()==Some(libc::EPERM)) {
            return Err(Error::Forbidden);
        }
    }
    for family in [libc::AF_INET,libc::AF_INET6,libc::AF_UNIX] {
        // SAFETY: socket() takes only scalar ABI constants and no raw pointers.
        let denied = unsafe { libc::socket(family, libc::SOCK_STREAM, 0) };
        if denied != -1 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
            return Err(Error::Forbidden);
        }
    }
    Ok(())
}
