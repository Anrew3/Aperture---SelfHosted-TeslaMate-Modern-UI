//! Process hardening at startup: keep secrets out of core dumps and away from same-user
//! `ptrace`/`/proc/<pid>/mem` readers (docs/SECRETS.md).
//!
//! Linux: `prctl(PR_SET_DUMPABLE, 0)` and `setrlimit(RLIMIT_CORE, 0)`. Elsewhere a no-op.
//!
//! Not done: `mlock` of the decrypted secrets. The map is a handful of short strings in
//! ordinary heap allocations (`SecretString`), which `mlock` cannot pin reliably without a
//! custom allocator; containers usually have a small `RLIMIT_MEMLOCK` and no swap. The values
//! are zeroized on drop instead.

/// Applies the hardening; returns what was applied (for one log line).
pub fn apply() -> &'static str {
    imp()
}

#[cfg(target_os = "linux")]
fn imp() -> &'static str {
    // SAFETY: plain syscalls with constant arguments and a valid pointer to a local struct.
    let dumpable = unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } == 0;
    let lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: see above.
    let core = unsafe { libc::setrlimit(libc::RLIMIT_CORE, &lim) } == 0;
    match (dumpable, core) {
        (true, true) => "non-dumpable, core dumps off",
        (true, false) => "non-dumpable (could not disable core dumps)",
        (false, true) => "core dumps off (could not set non-dumpable)",
        (false, false) => "failed",
    }
}

#[cfg(not(target_os = "linux"))]
fn imp() -> &'static str {
    "not applicable on this OS"
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn linux_hardening_applies() {
        assert_eq!(super::apply(), "non-dumpable, core dumps off");
        // SAFETY: read-only query.
        assert_eq!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) }, 0);
    }
}
