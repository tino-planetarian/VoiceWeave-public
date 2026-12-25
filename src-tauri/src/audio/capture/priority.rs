//! The capture thread's priority, so a busy PC does not make it lose audio.

/// CPAL's WASAPI thread is only promoted with its optional `realtime` feature, which is
/// off here, so the capture thread would compete at normal priority and lose packets
/// (reported as Xrun) under load. The data callback runs on that thread: join the
/// Multimedia Class Scheduler "Pro Audio" task, or fall back to a high thread priority.
#[cfg(windows)]
pub(super) fn boost_capture_thread() -> bool {
    use windows_sys::Win32::System::Threading::{
        AvSetMmThreadCharacteristicsW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: plain Win32 calls on the current thread with a static NUL-terminated name.
    unsafe {
        let mut task_index = 0_u32;
        if !AvSetMmThreadCharacteristicsW(windows_sys::w!("Pro Audio"), &mut task_index).is_null() {
            return true;
        }
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) != 0
    }
}

#[cfg(not(windows))]
pub(super) fn boost_capture_thread() -> bool {
    false
}

/// Register with the scheduler once at start-up, on a throwaway thread. The first
/// registration in a process sets up its connection to the scheduler service; done inside
/// the first data callback of the first recording, it may delay that callback enough to
/// lose a packet (hypothesis for the Xrun 0.02 s into the first recording after start).
#[cfg(windows)]
pub fn prepare_capture_priority() {
    use windows_sys::Win32::System::Threading::{
        AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
    };
    let _ = std::thread::Builder::new()
        .name("capture-priority-warmup".into())
        .spawn(|| {
            // SAFETY: plain Win32 calls on this thread; the handle is reverted right away.
            unsafe {
                let mut task_index = 0_u32;
                let handle =
                    AvSetMmThreadCharacteristicsW(windows_sys::w!("Pro Audio"), &mut task_index);
                if !handle.is_null() {
                    AvRevertMmThreadCharacteristics(handle);
                }
            }
        });
}

#[cfg(not(windows))]
pub fn prepare_capture_priority() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn first_callback_promotes_only_its_own_thread() {
        // A dedicated thread stands in for CPAL's capture thread; the test thread is untouched.
        let promoted = std::thread::spawn(boost_capture_thread).join().unwrap();
        assert!(promoted, "MMCSS or high-priority fallback must succeed");
    }
}
