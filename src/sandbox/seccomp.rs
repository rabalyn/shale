//! The seccomp filter that keeps a confined program from making a unix socket (SEC-060, SEC-B13 I-14). Landlock (to
//! ABI 7) does not govern `connect()` to a unix socket with a *path*, so a hijacked program could reach the session's
//! D-Bus (`/run/user/<uid>/bus`) and have `systemd --user` start a program without any sandbox. The program cannot
//! connect without a socket, so `socket(AF_UNIX, …)` fails with `EPERM`. `socketpair` stays (both ends are inside the
//! program, nothing outside is reached). `io_uring_setup` fails too: an io_uring can make a socket (`IORING_OP_SOCKET`)
//! without the `socket` system call. The filter is made before the fork (it allocates) and installed between the fork
//! and the exec with one `prctl` (no allocation). The filter also refuses `ptrace`, `process_vm_readv`/`writev` and
//! `pidfd_getfd` (EXT-031): a confined program cannot read or change another process of the same user.
//!
//! The rules are for the architecture Shale was built for (x86_64, aarch64). A system call of another architecture of
//! the same kernel (32-bit code on x86_64 has `socketcall` and other numbers) fails with `EPERM`, and so does one with
//! the x32 bit on x86_64. On any other architecture there is no filter and [`filter`] says so.

use std::io;

/// `EPERM`, the answer of every refused call.
const DENY: u32 = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
const ALLOW: u32 = 0x7fff_0000;

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
#[cfg(target_arch = "x86_64")]
const BPF_JMP_JSET_K: u16 = 0x45;
const BPF_RET_K: u16 = 0x06;

/// `offsetof(struct seccomp_data, nr)`, `arch` and `args[0]` (its low word: both architectures are little endian).
const OFFSET_NR: u32 = 0;
const OFFSET_ARCH: u32 = 4;
const OFFSET_ARG0: u32 = 16;

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: Option<u32> = Some(0xC000_003E);
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: Option<u32> = Some(0xC000_00B7);
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const AUDIT_ARCH: Option<u32> = None;

/// The x32 ABI of x86_64 marks its system calls with this bit.
#[cfg(target_arch = "x86_64")]
const X32_BIT: u32 = 0x4000_0000;

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter { code, jt: 0, jf: 0, k }
}

fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

/// The filter, or `None` on an architecture it has no rules for.
pub fn filter() -> Option<Vec<libc::sock_filter>> {
    let arch = AUDIT_ARCH?;
    let mut f = vec![
        // another architecture: refused whole
        stmt(BPF_LD_W_ABS, OFFSET_ARCH),
        jump(BPF_JMP_JEQ_K, arch, 1, 0),
        stmt(BPF_RET_K, DENY),
        stmt(BPF_LD_W_ABS, OFFSET_NR),
    ];
    #[cfg(target_arch = "x86_64")]
    {
        f.push(jump(BPF_JMP_JSET_K, X32_BIT, 0, 1));
        f.push(stmt(BPF_RET_K, DENY));
    }
    // a program may not look into or take over another process of the person's (same user: Landlock does not
    // govern these, and Yama is not on every system): no `ptrace`, no reading or writing another process's memory, no
    // taking one of its descriptors
    for nr in [libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_pidfd_getfd] {
        f.extend([jump(BPF_JMP_JEQ_K, nr as u32, 0, 1), stmt(BPF_RET_K, DENY)]);
    }
    f.extend([
        jump(BPF_JMP_JEQ_K, libc::SYS_io_uring_setup as u32, 0, 1),
        stmt(BPF_RET_K, DENY),
        jump(BPF_JMP_JEQ_K, libc::SYS_socket as u32, 1, 0),
        stmt(BPF_RET_K, ALLOW),
        stmt(BPF_LD_W_ABS, OFFSET_ARG0),
        jump(BPF_JMP_JEQ_K, libc::AF_UNIX as u32, 0, 1),
        stmt(BPF_RET_K, DENY),
        stmt(BPF_RET_K, ALLOW),
    ]);
    Some(f)
}

/// Install `program` on the calling thread (and so on the exec'd program). Needs `PR_SET_NO_NEW_PRIVS`. One system
/// call, nothing allocated: runs between the fork and the exec.
pub fn install(program: &[libc::sock_filter]) -> io::Result<()> {
    let prog = libc::sock_fprog { len: program.len() as u16, filter: program.as_ptr() as *mut libc::sock_filter };
    // SAFETY: `prog` points at `program`, which is valid for the call; the kernel copies the filter
    let r = unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER as libc::c_ulong, &prog as *const libc::sock_fprog, 0, 0) };
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
