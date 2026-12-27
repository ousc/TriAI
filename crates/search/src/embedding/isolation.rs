//! Install the worker's restrictions in the forked child, before exec and
//! before the dynamic loader or any model code can observe the request.
use std::{io,process::Command};

#[cfg(not(all(target_os="linux",target_arch="x86_64")))]
pub(super) fn restrict(_: &mut Command)->io::Result<()>{
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
pub(super) fn restrict(command:&mut Command)->io::Result<()>{
    use std::os::unix::process::CommandExt;
    // Classic BPF on the x86_64 seccomp_data layout. Default deny includes
    // sockets, io_uring, namespace changes, process tracing and file mutation.
    const LOAD:u16=0x20;
    const EQ:u16=0x15;
    const SET:u16=0x45;
    const RET:u16=0x06;
    let ins=|code,jt,jf,k|libc::sock_filter{code,jt,jf,k};
    let allow=libc::SECCOMP_RET_ALLOW;
    let deny=libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
    let unavailable=libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32;
    let mut program=vec![
        ins(LOAD,0,0,4),
        ins(EQ,1,0,0xc000003e),
        ins(RET,0,0,deny),
        ins(LOAD,0,0,0),
        // libc falls back to clone when clone3 is unavailable. Allow threads
        // for ONNX and tokenization, but no separate descendant processes.
        ins(EQ,0,1,libc::SYS_clone3 as u32),
        ins(RET,0,0,unavailable),
        ins(EQ,0,4,libc::SYS_clone as u32),
        ins(LOAD,0,0,16),
        ins(SET,1,0,libc::CLONE_THREAD as u32),
        ins(RET,0,0,deny),
        ins(RET,0,0,allow),
    ];
    let mutation=(libc::O_ACCMODE|libc::O_CREAT|libc::O_TRUNC|libc::O_APPEND
        |(libc::O_TMPFILE & !libc::O_DIRECTORY)) as u32;
    for (call,offset) in [(libc::SYS_open,24),(libc::SYS_openat,32)]{
        program.extend([
            ins(EQ,0,4,call as u32),
            ins(LOAD,0,0,offset),
            ins(SET,0,1,mutation),
            ins(RET,0,0,deny),
            ins(RET,0,0,allow),
        ]);
    }
    for call in [
        libc::SYS_execve,libc::SYS_exit,libc::SYS_exit_group,
        libc::SYS_read,libc::SYS_readv,libc::SYS_pread64,libc::SYS_write,libc::SYS_writev,
        libc::SYS_lseek,libc::SYS_close,libc::SYS_fcntl,libc::SYS_getcwd,
        libc::SYS_getdents64,libc::SYS_readlink,libc::SYS_readlinkat,
        libc::SYS_access,libc::SYS_faccessat,libc::SYS_faccessat2,libc::SYS_newfstatat,
        libc::SYS_stat,libc::SYS_lstat,libc::SYS_fstat,libc::SYS_statx,libc::SYS_statfs,
        libc::SYS_poll,libc::SYS_ppoll,libc::SYS_pselect6,libc::SYS_select,
        libc::SYS_getpid,libc::SYS_getppid,libc::SYS_gettid,libc::SYS_getuid,
        libc::SYS_getgid,libc::SYS_geteuid,libc::SYS_getegid,libc::SYS_getrandom,
        libc::SYS_uname,libc::SYS_sysinfo,libc::SYS_getcpu,libc::SYS_getrusage,
        libc::SYS_getrlimit,libc::SYS_prlimit64,libc::SYS_arch_prctl,
        libc::SYS_rt_sigaction,libc::SYS_rt_sigreturn,libc::SYS_rt_sigprocmask,
        libc::SYS_sigaltstack,libc::SYS_set_tid_address,libc::SYS_set_robust_list,
        libc::SYS_rseq,libc::SYS_futex,libc::SYS_sched_yield,libc::SYS_sched_getaffinity,
        libc::SYS_nanosleep,libc::SYS_clock_nanosleep,libc::SYS_clock_gettime,
        libc::SYS_clock_getres,libc::SYS_gettimeofday,libc::SYS_time,
        libc::SYS_brk,libc::SYS_mmap,libc::SYS_mprotect,libc::SYS_mremap,
        libc::SYS_munmap,libc::SYS_madvise,libc::SYS_membarrier,
    ]{
        program.push(ins(EQ,0,1,call as u32));
        program.push(ins(RET,0,0,allow));
    }
    program.push(ins(RET,0,0,deny));
    // SAFETY: only scalar syscalls and errno access after fork. The filter
    // was allocated in the parent; seccomp copies it before exec. CLOEXEC
    // preserves Rust's spawn-error pipe until a successful exec closes it.
    unsafe{
        command.pre_exec(move||{
            let filter=libc::sock_fprog{
                len:program.len() as u16,filter:program.as_ptr().cast_mut(),
            };
            if libc::syscall(libc::SYS_close_range,3u32,u32::MAX,libc::CLOSE_RANGE_CLOEXEC)!=0
                ||libc::prctl(libc::PR_SET_NO_NEW_PRIVS,1,0,0,0)!=0
                ||libc::syscall(libc::SYS_seccomp,libc::SECCOMP_SET_MODE_FILTER,0u32,&filter)!=0{
                return Err(io::Error::last_os_error())
            }
            // Probe only socket creation, never connect to any endpoint.
            if libc::socket(libc::AF_INET,libc::SOCK_STREAM,0)!=-1
                ||io::Error::last_os_error().raw_os_error()!=Some(libc::EPERM){
                return Err(io::Error::from_raw_os_error(libc::EPERM))
            }
            Ok(())
        });
    }
    Ok(())
}

#[cfg(all(test,target_os="linux",target_arch="x86_64"))]
mod tests{
    use super::*;

    // Execute the real kernel policy in a disposable child, never in the
    // parent test runner. Exercise thread creation as an inference runtime does.
    #[test]
    fn kernel_policy_survives_exec_and_thread_creation(){
        const PROBE:&str="TRIAI_EMBED_ISOLATION_PROBE";
        if std::env::var_os(PROBE).is_some(){
            crate::embedding::verify_worker_isolation().unwrap();
            std::thread::spawn(crate::embedding::verify_worker_isolation).join().unwrap().unwrap();
            println!("worker-probe-ok");
            return
        }
        let mut child=Command::new(std::env::current_exe().unwrap());
        child.env_clear().env(PROBE,"1")
            .args(["--exact","embedding::isolation::tests::kernel_policy_survives_exec_and_thread_creation",
                "--nocapture","--test-threads=1"]);
        restrict(&mut child).unwrap();
        let output=child.output().unwrap();
        assert!(output.status.success(),"{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("worker-probe-ok"),"{output:?}");
    }
}
