//! How much of the PC's memory is in use.

pub(crate) mod apps;
pub(crate) mod gate;
pub(crate) mod prompt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct MemoryState {
    /// Percent of physical memory in use.
    pub load_percent: u32,
    pub available_mb: u64,
    /// Committed memory (RAM plus page file) in use, in percent of the limit.
    pub commit_percent: u32,
    /// Committed memory still available before the limit, in MB. Absent in records
    /// written before 2026-12-15.
    #[serde(default)]
    pub commit_free_mb: Option<u64>,
}

impl MemoryState {
    pub fn now() -> Option<Self> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 || status.ullTotalPageFile == 0 {
            return None;
        }
        let used_commit = status.ullTotalPageFile - status.ullAvailPageFile;
        Some(Self {
            load_percent: status.dwMemoryLoad,
            available_mb: status.ullAvailPhys / (1024 * 1024),
            commit_percent: (used_commit * 100 / status.ullTotalPageFile) as u32,
            commit_free_mb: Some(status.ullAvailPageFile / (1024 * 1024)),
        })
    }
}
