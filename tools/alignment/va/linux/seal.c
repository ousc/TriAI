// Minimal Linux x86_64 runner for the VA1 producer. Never fall back to unsealed execution.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/landlock.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <stdint.h>

#if !defined(__x86_64__) || defined(__ILP32__)
#error This launcher needs the Linux x86_64 native syscall ABI
#endif

// libseccomp.so.2 public interface. Some servers lack the development package.
extern void *seccomp_init(uint32_t);
extern int seccomp_load(void *);
extern int seccomp_rule_add(void *, uint32_t, int, unsigned int, ...);

static void die(const char *what) { perror(what); exit(125); }
static void allow(int rules, const char *name, uint64_t access) {
    int fd = open(name, O_PATH|O_CLOEXEC);
    if (fd < 0) die(name);
    struct stat st;
    if (fstat(fd,&st)) die("fstat");
    if (!S_ISDIR(st.st_mode)) access &= ~LANDLOCK_ACCESS_FS_READ_DIR;
    struct landlock_path_beneath_attr grant = {.parent_fd=fd,.allowed_access=access};
    if (syscall(SYS_landlock_add_rule,rules,LANDLOCK_RULE_PATH_BENEATH,&grant,0)) die(name);
    close(fd);
}

static void restrict_syscalls(void) {
    // Allow file operations (Landlock mediates contents), process-local memory,
    // clocks and signals. No sockets, io_uring, IPC, ptrace, mount or fork.
    void *ctx=seccomp_init(0x00050000U | EPERM);
    int calls[]={
        SYS_read,SYS_readv,SYS_pread64,SYS_write,SYS_writev,SYS_pwrite64,
        SYS_openat,SYS_close,SYS_lseek,SYS_fcntl,SYS_flock,SYS_getdents64,
        SYS_readlink,SYS_readlinkat,SYS_getcwd,SYS_newfstatat,SYS_statx,SYS_fstat,
        SYS_access,SYS_faccessat,SYS_faccessat2,SYS_unlink,SYS_unlinkat,
        SYS_rename,SYS_renameat,SYS_renameat2,SYS_mkdir,SYS_mkdirat,SYS_rmdir,
        SYS_fdatasync,SYS_fsync,SYS_ftruncate,SYS_copy_file_range,SYS_sendfile,
        SYS_mmap,SYS_mprotect,SYS_munmap,SYS_mremap,SYS_brk,SYS_madvise,
        SYS_arch_prctl,SYS_set_tid_address,SYS_set_robust_list,SYS_rseq,
        SYS_rt_sigreturn,SYS_rt_sigaction,SYS_rt_sigprocmask,SYS_sigaltstack,
        SYS_getrandom,SYS_prlimit64,SYS_futex,SYS_sched_getaffinity,
        SYS_clock_gettime,SYS_nanosleep,SYS_clock_nanosleep,SYS_gettimeofday,
        SYS_getpid,SYS_gettid,SYS_getuid,SYS_geteuid,SYS_getgid,SYS_getegid,
        SYS_exit,SYS_exit_group,SYS_execve,SYS_poll,SYS_ppoll
    };
    if (!ctx) die("seccomp_init");
    for(size_t i=0;i<sizeof(calls)/sizeof(*calls);i++)
        if (seccomp_rule_add(ctx,0x7fff0000U,calls[i],0)) die("seccomp_rule_add");
    if (seccomp_load(ctx)) die("seccomp_load");
}

int main(int argc,char **argv) {
    if(argc<4) return 125;
    int probe=!strcmp(argv[2],"probe");
    int build=!strcmp(argv[2],"build");
    if (!(probe || build || !strcmp(argv[2],"query"))) return 125;
    if (build && argc!=9) return 125;
    int abi=syscall(SYS_landlock_create_ruleset,NULL,0,LANDLOCK_CREATE_RULESET_VERSION);
    if(abi<3) die("Landlock ABI < 3");
    struct landlock_ruleset_attr mask={.handled_access_fs=(1ULL<<15)-1};
    int rules=syscall(SYS_landlock_create_ruleset,&mask,sizeof(mask),0);
    if(rules<0) die("landlock_create_ruleset");
    const uint64_t read=LANDLOCK_ACCESS_FS_READ_FILE|LANDLOCK_ACCESS_FS_READ_DIR;
    const uint64_t write=read|LANDLOCK_ACCESS_FS_WRITE_FILE|LANDLOCK_ACCESS_FS_MAKE_DIR|
        LANDLOCK_ACCESS_FS_MAKE_REG|LANDLOCK_ACCESS_FS_TRUNCATE|
        LANDLOCK_ACCESS_FS_REMOVE_FILE|LANDLOCK_ACCESS_FS_REMOVE_DIR;
    allow(rules,argv[1],read|LANDLOCK_ACCESS_FS_EXECUTE);
    allow(rules,"/lib64/ld-linux-x86-64.so.2",read|LANDLOCK_ACCESS_FS_EXECUTE);
    allow(rules,"/lib/x86_64-linux-gnu/libc.so.6",read);
    allow(rules,"/lib/x86_64-linux-gnu/libm.so.6",read);
    allow(rules,"/lib/x86_64-linux-gnu/libgcc_s.so.1",read);
    allow(rules,argv[3],read);
    if(build){
        for(int i=4;i<6;i++) allow(rules,argv[i],read);
        allow(rules,argv[6],write);
        allow(rules,argv[8],write|LANDLOCK_ACCESS_FS_REFER); // fresh parent of output, supplied by launcher
        argv[8]=NULL;
    }
    if (prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)) die("no_new_privs");
    if (syscall(SYS_landlock_restrict_self,rules,0)) die("landlock_restrict_self");
    close(rules);
    restrict_syscalls();
    if(probe) {
        int fd=open(argv[3],O_RDONLY);
        if(fd<0)die("allowed file");
        close(fd);
        if(open(argv[3],O_WRONLY)>=0 || errno!=EACCES) return 126;
        for(int i=4;i<argc;i++)
            if(open(argv[i],O_RDONLY)>=0 || errno!=EACCES) return 126;
        int domains[]={AF_INET,AF_INET6,AF_UNIX};
        for(int i=0;i<3;i++) if(socket(domains[i],SOCK_STREAM,0)>=0||errno!=EPERM) return 126;
        printf("Landlock ABI %d: allowed read; denied write and %d unrelated reads; seccomp denied IPv4/IPv6/Unix sockets\n",abi,argc-4);
        return 0;
    }
    char *env[]={"LANG=C",NULL};
    execve(argv[1],argv+1,env);
    die("execve");
}
