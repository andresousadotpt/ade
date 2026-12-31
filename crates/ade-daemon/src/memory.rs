//! The memory of this process, as the system counts it.

use anyhow::Result;

/// The number that Activity Monitor shows as "Memory".
#[cfg(target_os = "macos")]
pub fn footprint_bytes() -> Result<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the standard library has no call for this. `usage` is large enough for version 4,
    // which is the version asked for, and every field is an integer, so zeroed memory is valid.
    #[expect(unsafe_code, reason = "macOS offers this number only through C")]
    let (status, usage) = unsafe {
        let status = libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V4,
            usage.as_mut_ptr().cast(),
        );
        (status, usage.assume_init())
    };
    if status != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(usage.ri_phys_footprint)
}

/// Memory that belongs to this process alone, without files that the system can drop.
#[cfg(target_os = "linux")]
pub fn footprint_bytes() -> Result<u64> {
    use anyhow::Context;
    let status = std::fs::read_to_string("/proc/self/status")?;
    let kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("RssAnon:"))
        .and_then(|value| value.trim().strip_suffix("kB"))
        .and_then(|value| value.trim().parse().ok())
        .context("no RssAnon in /proc/self/status")?;
    Ok(kib * 1024)
}
