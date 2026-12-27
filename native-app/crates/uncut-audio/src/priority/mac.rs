#![expect(
    deprecated,
    reason = "libc points to another crate for the calls of Mach"
)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{NonNull, null_mut};
use std::time::Duration;

use super::budget::{Budget, SHARE};
use crate::HostTime;

/// The thread asks for this much of every period, in seconds, and to be done with it by the limit.
const PERIOD: f64 = 0.010;
const WORK: f64 = PERIOD * SHARE;
const LIMIT: f64 = 0.005;
/// Above other ordinary threads by as much as those that the user waits for.
const ORDINARY: c_int = 16;

/// The calling thread runs as soon as it has to, like the callback of the device, also while other
/// programs keep the computer busy.
pub fn keep_up_with_sound() {
    let mut policy = libc::thread_time_constraint_policy_data_t {
        period: ticks(PERIOD) as u32,
        computation: ticks(WORK) as u32,
        constraint: ticks(LIMIT) as u32,
        preemptible: 1,
    };
    // SAFETY: the policy matches its kind and count and lives through the call, which changes the
    // calling thread only. When it is refused the thread stays as it is.
    unsafe {
        libc::thread_policy_set(
            this_thread(),
            libc::THREAD_TIME_CONSTRAINT_POLICY as u32,
            (&raw mut policy).cast(),
            libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
        );
    }
}

/// The system doesn't take a thread back into its class of service. A fixed priority stands in for
/// it: one that sinks with the work done leaves the sound behind on a busy computer.
fn be_ordinary() {
    let mut fixed = libc::thread_extended_policy { timeshare: 0 };
    let mut precedence = libc::thread_precedence_policy {
        importance: ORDINARY,
    };
    // SAFETY: both policies match their kinds and counts and live through the calls, which change
    // the calling thread only.
    unsafe {
        libc::thread_policy_set(
            this_thread(),
            libc::THREAD_EXTENDED_POLICY as u32,
            (&raw mut fixed).cast(),
            libc::THREAD_EXTENDED_POLICY_COUNT,
        );
        libc::thread_policy_set(
            this_thread(),
            libc::THREAD_PRECEDENCE_POLICY as u32,
            (&raw mut precedence).cast(),
            libc::THREAD_PRECEDENCE_POLICY_COUNT,
        );
    }
}

fn this_thread() -> libc::thread_act_t {
    // SAFETY: it asks for the calling thread's own port, which nobody has to give back.
    unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) }
}

fn ticks(seconds: f64) -> u64 {
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: the call fills the value it is given.
    unsafe { libc::mach_timebase_info(&raw mut base) };
    (seconds * 1e9 * f64::from(base.denom.max(1)) / f64::from(base.numer.max(1))) as u64
}

/// Keeps the calling thread as urgent as its budget allows. Belongs to that thread.
pub struct Urgency {
    budget: Budget,
    is_urgent: bool,
    interval: Option<WorkInterval>,
    counted: (HostTime, Duration),
}

impl Urgency {
    /// For the calling thread.
    pub fn claim() -> Self {
        keep_up_with_sound();
        Self {
            budget: Budget::default(),
            is_urgent: true,
            interval: WorkInterval::new(),
            counted: (HostTime::now(), processor_time()),
        }
    }

    /// After a wait.
    pub fn begin(&mut self) {
        self.count();
        if let Some(interval) = &mut self.interval {
            interval.start(ticks(WORK));
        }
    }

    /// Between two pieces of work.
    pub fn go_on(&mut self) {
        self.count();
    }

    /// Whether there is time for work that can wait.
    pub fn has_spare(&self) -> bool {
        self.budget.has_spare()
    }

    /// Before a wait.
    pub fn rest(&mut self) {
        if let Some(interval) = &mut self.interval {
            interval.finish();
        }
        self.count();
    }

    fn count(&mut self) {
        let now = (HostTime::now(), processor_time());
        let before = std::mem::replace(&mut self.counted, now);
        let passed = Duration::from_nanos(now.0.0.saturating_sub(before.0.0));
        let used = now.1.saturating_sub(before.1);
        let is_urgent = self.budget.allows(passed, used);
        if is_urgent != self.is_urgent {
            self.is_urgent = is_urgent;
            if is_urgent {
                keep_up_with_sound();
            } else {
                be_ordinary();
            }
        }
    }
}

/// What the calling thread has had of the processors.
fn processor_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a timespec to write to, and every Mac we run on has the clock.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// Tells the system when the thread works for the sound, so that it runs the processors as fast as
/// that needs. Apple asks for one of its own for a thread that doesn't work in the callback's
/// rhythm; those that do join the one of the device.
struct WorkInterval {
    group: NonNull<c_void>,
    token: JoinToken,
    is_started: bool,
}

/// `os_workgroup_join_token_s`
#[repr(C)]
struct JoinToken {
    signature: u32,
    opaque: [c_char; 36],
}

/// `OS_CLOCK_MACH_ABSOLUTE_TIME`
const MACH_TIME: u32 = 32;
const NAME: &CStr = c"uncut-mix";

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioWorkIntervalCreate(
        name: *const c_char,
        clock: u32,
        attributes: *mut c_void,
    ) -> *mut c_void;
}

unsafe extern "C" {
    fn os_workgroup_join(group: *mut c_void, token: *mut JoinToken) -> c_int;
    fn os_workgroup_leave(group: *mut c_void, token: *mut JoinToken);
    fn os_workgroup_interval_start(
        group: *mut c_void,
        start: u64,
        deadline: u64,
        data: *mut c_void,
    ) -> c_int;
    fn os_workgroup_interval_finish(group: *mut c_void, data: *mut c_void) -> c_int;
    fn os_release(object: *mut c_void);
}

impl WorkInterval {
    fn new() -> Option<Self> {
        // SAFETY: the name lives forever, and there may be no attributes.
        let group = unsafe { AudioWorkIntervalCreate(NAME.as_ptr(), MACH_TIME, null_mut()) };
        let group = NonNull::new(group)?;
        let mut token = JoinToken {
            signature: 0,
            opaque: [0; 36],
        };
        // SAFETY: the group was just made, and the token has the size of the system's.
        let joined = unsafe { os_workgroup_join(group.as_ptr(), &raw mut token) };
        if joined != 0 {
            // SAFETY: nobody else has the group.
            unsafe { os_release(group.as_ptr()) };
            return None;
        }
        Some(Self {
            group,
            token,
            is_started: false,
        })
    }

    fn start(&mut self, length: u64) {
        // SAFETY: the thread is in the group, and no interval of it runs.
        self.is_started = unsafe {
            let now = libc::mach_absolute_time();
            os_workgroup_interval_start(self.group.as_ptr(), now, now + length, null_mut()) == 0
        };
    }

    fn finish(&mut self) {
        if std::mem::take(&mut self.is_started) {
            // SAFETY: the thread is in the group and has started an interval.
            unsafe { os_workgroup_interval_finish(self.group.as_ptr(), null_mut()) };
        }
    }
}

impl Drop for WorkInterval {
    fn drop(&mut self) {
        self.finish();
        // SAFETY: the thread joined the group with this token, and nobody else has the group. It
        // can't be another thread: raw pointers aren't sent to one.
        unsafe {
            os_workgroup_leave(self.group.as_ptr(), &raw mut self.token);
            os_release(self.group.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::MaybeUninit;

    use super::*;

    /// Threads that the system runs in time are above all others.
    const REALTIME: i32 = 97;

    fn priority() -> i32 {
        let mut info = MaybeUninit::<libc::thread_extended_info>::zeroed();
        let mut count = libc::THREAD_EXTENDED_INFO_COUNT;
        // SAFETY: there is room for the info asked for, and zeros are valid in it.
        unsafe {
            libc::thread_info(
                this_thread(),
                libc::THREAD_EXTENDED_INFO as u32,
                info.as_mut_ptr().cast(),
                &raw mut count,
            );
            info.assume_init().pth_priority
        }
    }

    fn work_for(time: Duration) {
        let until = processor_time() + time;
        while processor_time() < until {
            std::hint::spin_loop();
        }
    }

    #[test]
    fn a_thread_over_its_share_is_an_ordinary_one_until_it_has_rested() {
        let mut urgency = Urgency::claim();
        assert!(urgency.interval.is_some());
        urgency.begin();
        assert!(urgency.interval.as_ref().unwrap().is_started);
        assert!(priority() >= REALTIME, "{}", priority());
        work_for(Duration::from_millis(60));
        urgency.go_on();
        assert!(priority() < 64, "{}", priority());
        urgency.rest();
        std::thread::sleep(Duration::from_millis(400));
        urgency.begin();
        assert!(priority() >= REALTIME, "{}", priority());
    }
}
