//! Time and memory limits for this process. A damaged book can ask for far too much of both, and
//! Minji cannot stop itself safely.
use std::{
    process::exit,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

/// When to give up, in milliseconds since the start. 0 while waiting for a request.
static END: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// End the process unless the work finishes in time. 0 waits forever.
pub fn deadline(seconds: u64) {
    END.store(
        if seconds == 0 {
            0
        } else {
            now() + seconds * 1000
        },
        SeqCst,
    );
}

/// Call once, before reading the document. `memory` is the most that it can use, in bytes.
pub fn start(memory: usize) -> Option<()> {
    limit(memory)?;
    now();
    std::thread::Builder::new()
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(if cfg!(target_os = "macos") {
                    50
                } else {
                    250
                }));
                let end = END.load(SeqCst);
                if end != 0 && now() > end || excessive(memory) {
                    exit(1)
                }
            }
        })
        .ok()?;
    Some(())
}

#[cfg(target_os = "linux")]
fn limit(memory: usize) -> Option<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let limit = Some(memory as u64);
    setrlimit(
        Resource::As,
        Rlimit {
            current: limit,
            maximum: limit,
        },
    )
    .ok()
}

#[cfg(windows)]
fn limit(memory: usize) -> Option<()> {
    use windows_sys::Win32::System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::GetCurrentProcess,
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = memory;
    // SAFETY: the job has no name or attributes, and `limits` lives through the call that reads
    // it. The handle stays open on purpose: it closes when this process ends.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        (!job.is_null()
            && SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0)
            .then_some(())
    }
}

/// macOS accepts a limit but does not enforce it, so `excessive` looks at the memory in use.
#[cfg(not(any(target_os = "linux", windows)))]
fn limit(_: usize) -> Option<()> {
    Some(())
}

#[cfg(target_os = "macos")]
fn excessive(memory: usize) -> bool {
    // SAFETY: all zeros is a valid value of this plain structure, and the call only writes one of
    // the version it is told.
    unsafe {
        let mut usage: libc::rusage_info_v2 = std::mem::zeroed();
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            (&raw mut usage).cast(),
        ) == 0
            && usage.ri_phys_footprint > memory as u64
    }
}

#[cfg(not(target_os = "macos"))]
fn excessive(_: usize) -> bool {
    false
}
