//! Notes in the log about a server that lives and doesn't answer, which leaves no other trace.

use std::sync::Weak;
use std::time::Duration;

use tokio::time::{Instant, sleep};

use crate::service::Core;

const TICK: Duration = Duration::from_secs(1);
/// An answer or a tick this late is written down.
const STALL: Duration = Duration::from_secs(2);
const HEARTBEAT: Duration = Duration::from_secs(60);
/// With less of a late tick spent on the processor, the program wasn't running.
const BUSY_SHARE: f64 = 0.2;

/// Runs until the service ends.
pub(crate) async fn watch(core: Weak<Core>) {
    let mut last_beat = Instant::now();
    loop {
        let (asleep_at, spent) = (Instant::now(), processor_time());
        sleep(TICK).await;
        let late = asleep_at.elapsed().saturating_sub(TICK);
        if late >= STALL {
            let spent = processor_time().saturating_sub(spent);
            tracing::warn!("{}", late_tick(late, spent));
        }
        let asked_at = Instant::now();
        let Some(answer) = core.upgrade().map(|core| core.project.ask(|_| Ok(()))) else {
            return;
        };
        if answer.await.is_ok() && asked_at.elapsed() >= STALL {
            let seconds = asked_at.elapsed().as_secs_f64();
            tracing::warn!(
                "the project didn't answer for {seconds:.1} s ({})",
                memory()
            );
        }
        if last_beat.elapsed() >= HEARTBEAT {
            last_beat = Instant::now();
            tracing::info!("alive ({})", memory());
        }
    }
}

fn late_tick(late: Duration, spent: Duration) -> String {
    let (late, spent) = (late.as_secs_f64(), spent.as_secs_f64());
    let memory = memory();
    if spent >= late * BUSY_SHARE {
        format!("stalled for {late:.1} s ({memory}, processor {spent:.1} s)")
    } else {
        format!(
            "not running for {late:.1} s: the computer slept or the program was paused ({memory})"
        )
    }
}

fn processor_time() -> Duration {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
    Duration::try_from(time).unwrap_or_default()
}

fn memory() -> String {
    match memory_bytes() {
        Some(bytes) => format!("{} MB", bytes / (1024 * 1024)),
        None => "memory unknown".to_string(),
    }
}

#[cfg(target_os = "linux")]
fn memory_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = text.split_ascii_whitespace().nth(1)?.parse().ok()?;
    Some(pages * rustix::param::page_size() as u64)
}

#[cfg(target_os = "macos")]
fn memory_bytes() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the buffer is of the version that is asked for, and all zeroes is a valid one.
    let usage = unsafe {
        let own = libc::getpid();
        let failed = libc::proc_pid_rusage(own, libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast());
        (failed == 0).then(|| usage.assume_init())
    };
    usage.map(|usage| usage.ri_phys_footprint)
}
