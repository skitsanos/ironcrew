use std::io;

pub(super) const LIMIT_SETUP_FAILED: i32 = 76;
pub(crate) const ALLOCATION_LIMIT: i32 = 77;

/// Headroom for 8 MiB data, 16 MiB output, intermediate values, and copies
/// of the worker protocol. Rendering gets a fresh budget in each process.
pub(crate) const BUDGET_BYTES: usize = 256 * 1024 * 1024;

#[cfg(unix)]
pub(super) fn configure() -> io::Result<()> {
    use nix::sys::resource::{Resource, getrlimit, setrlimit};

    let (soft, hard) = getrlimit(Resource::RLIMIT_AS)?;
    let limit = address_space_baseline()?.saturating_add(BUDGET_BYTES as u64);
    setrlimit(Resource::RLIMIT_AS, soft.min(limit), hard.min(limit))?;
    setrlimit(Resource::RLIMIT_CORE, 0, 0)?;
    Ok(())
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn address_space_baseline() -> io::Result<u64> {
    Ok(0)
}

#[cfg(target_os = "linux")]
fn address_space_baseline() -> io::Result<u64> {
    let stat = std::fs::read_to_string("/proc/self/statm")?;
    let pages = stat
        .split_ascii_whitespace()
        .next()
        .and_then(|field| field.parse::<u64>().ok());
    // The setup runs before reading any worker input. Native loaders and
    // emulated processes may already have reserved different amounts of VM.
    let page_size = unsafe { nix::libc::sysconf(nix::libc::_SC_PAGESIZE) };
    pages
        .filter(|_| page_size > 0)
        .and_then(|pages| pages.checked_mul(page_size as u64))
        .ok_or_else(|| io::Error::other("could not measure the worker address space"))
}

#[cfg(target_os = "macos")]
fn address_space_baseline() -> io::Result<u64> {
    use nix::libc::{PROC_PIDTASKINFO, proc_pidinfo, proc_taskinfo};
    use std::mem::{MaybeUninit, size_of};

    let mut info = MaybeUninit::<proc_taskinfo>::uninit();
    let size = size_of::<proc_taskinfo>() as i32;
    // proc_pidinfo initializes a proc_taskinfo only on a full-size return.
    let read = unsafe {
        proc_pidinfo(
            std::process::id() as i32,
            PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if read != size {
        return Err(io::Error::other(
            "could not measure the worker address space",
        ));
    }
    // Darwin reserves substantial address space before main. Bound new
    // mappings above this baseline and independently budget Rust allocations.
    Ok(unsafe { info.assume_init() }.pti_virtual_size)
}

#[cfg(windows)]
pub(super) fn configure() -> io::Result<()> {
    use std::mem::size_of;
    use std::ptr::null;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = BUDGET_BYTES;
    // Unnamed non-inherited job. Without kill-on-close it remains in force
    // while this worker is associated, even after we close our handle.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let configured = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
        let result = if configured {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        };
        CloseHandle(job);
        result
    }
}

#[cfg(not(any(unix, windows)))]
pub(super) fn configure() -> io::Result<()> {
    Err(io::Error::other(
        "template worker memory limits are unavailable",
    ))
}
