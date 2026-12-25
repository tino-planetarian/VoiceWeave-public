//! Advice when the PC is short of memory, and which programs use the most of it.
//!
//! The advice is about the memory free now (other programs in use), not the PC's size:
//! closing a large program usually helps. A PC with little memory in total is told about
//! the cloud mode as well, since closing programs may not be enough there. Program names
//! are only shown on the settings screen when the user asks; never logged or copied.

use crate::memory::MemoryState;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The advice is shown at most this often.
const ADVICE_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// A PC with less memory than this in total is told about the cloud mode too.
const SMALL_PC_MB: u64 = 12 * 1024;

pub const ADVICE: &str = "メモリの空きが少なくなっています。使っていない大きなアプリやブラウザーのタブを閉じると、認識が速く安定しやすくなります（設定の「診断」で、多く使っているアプリを確かめられます）";
pub const ADVICE_SMALL_PC: &str = "メモリの空きが少なくなっています。使っていない大きなアプリを閉じてください。このPCはメモリが少ないため、設定の「クラウドで認識」も向いています";

/// The advice for this memory state, or None when there is enough memory.
pub fn advice_for(memory: MemoryState, total_mb: Option<u64>) -> Option<&'static str> {
    if !crate::memory::gate::is_tight(memory) {
        return None;
    }
    Some(match total_mb {
        Some(total) if total < SMALL_PC_MB => ADVICE_SMALL_PC,
        _ => ADVICE,
    })
}

static LAST_ADVICE: Mutex<Option<Instant>> = Mutex::new(None);

/// The advice to show after a recording now, if memory is short and it was not shown in
/// the last ten minutes.
pub fn advice_now() -> Option<&'static str> {
    let advice = advice_for(MemoryState::now()?, total_mb())?;
    let mut last = LAST_ADVICE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.is_some_and(|at| at.elapsed() < ADVICE_INTERVAL) {
        return None;
    }
    *last = Some(Instant::now());
    Some(advice)
}

/// The PC's physical memory in megabytes.
pub fn total_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is sized and owned here.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return None;
    }
    Some(status.ullTotalPhys / (1024 * 1024))
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct AppMemory {
    /// The program's file name without ".exe".
    pub name: String,
    /// Memory it holds (private bytes of all its processes), in megabytes.
    pub mb: u64,
}

/// The programs holding the most memory, largest first. Processes of one program are
/// added together; those that cannot be read (system processes) are skipped.
pub fn top_apps(count: usize) -> Vec<AppMemory> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut totals: Vec<(String, u64)> = Vec::new();
    // SAFETY: plain Win32 calls; every handle opened here is closed here.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..std::mem::zeroed()
        };
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
            if !process.is_null() {
                let mut counters = PROCESS_MEMORY_COUNTERS_EX {
                    cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..std::mem::zeroed()
                };
                let read = K32GetProcessMemoryInfo(
                    process,
                    (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX)
                        .cast::<PROCESS_MEMORY_COUNTERS>(),
                    counters.cb,
                ) != 0;
                CloseHandle(process);
                if read {
                    let length = entry
                        .szExeFile
                        .iter()
                        .position(|&unit| unit == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = program_name(&String::from_utf16_lossy(&entry.szExeFile[..length]));
                    add_up(&mut totals, name, counters.PrivateUsage as u64);
                }
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    largest(totals, count)
}

/// Processes of one program count together. The figure is the memory each process has
/// been promised (private commit), not what it holds in physical memory now; processes
/// this app may not read are left out (review 2026-12, N-16).
fn add_up(totals: &mut Vec<(String, u64)>, name: String, bytes: u64) {
    match totals.iter_mut().find(|(known, _)| *known == name) {
        Some((_, total)) => *total += bytes,
        None => totals.push((name, bytes)),
    }
}

fn program_name(file: &str) -> String {
    let trimmed = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"));
    trimmed.unwrap_or(file).to_owned()
}

fn largest(mut totals: Vec<(String, u64)>, count: usize) -> Vec<AppMemory> {
    totals.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    totals
        .into_iter()
        .take(count)
        .map(|(name, bytes)| AppMemory {
            name,
            mb: bytes / (1024 * 1024),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(load_percent: u32, commit_free_mb: u64, available_mb: u64) -> MemoryState {
        MemoryState {
            load_percent,
            available_mb,
            commit_percent: 0,
            commit_free_mb: Some(commit_free_mb),
        }
    }

    #[test]
    fn advice_only_when_short_and_mentions_the_cloud_on_a_small_pc() {
        assert_eq!(advice_for(memory(73, 8_000, 4_000), Some(16_384)), None);
        // A large PC with a high percentage in use but gigabytes free is not short.
        assert_eq!(advice_for(memory(91, 8_000, 3_600), Some(40_960)), None);
        assert_eq!(
            advice_for(memory(91, 8_000, 1_400), Some(16_384)),
            Some(ADVICE)
        );
        // Commit nearly full (seen 2026-12-06: 96 %) counts as short.
        assert_eq!(
            advice_for(memory(87, 1_000, 2_000), Some(16_384)),
            Some(ADVICE)
        );
        assert_eq!(
            advice_for(memory(92, 3_000, 600), Some(8_192)),
            Some(ADVICE_SMALL_PC)
        );
    }

    #[test]
    fn processes_of_one_program_add_up_and_the_largest_come_first() {
        assert_eq!(program_name("firefox.exe"), "firefox");
        let mut totals = Vec::new();
        add_up(&mut totals, program_name("chrome.exe"), 200 << 20);
        add_up(&mut totals, program_name("Code.exe"), 50 << 20);
        add_up(&mut totals, program_name("chrome.exe"), 300 << 20);
        assert_eq!(
            totals,
            vec![
                ("chrome".to_owned(), 500 << 20),
                ("Code".to_owned(), 50 << 20)
            ]
        );
        let top = largest(
            vec![
                ("a".into(), 300 << 20),
                ("b".into(), 900 << 20),
                ("c".into(), 100 << 20),
            ],
            2,
        );
        assert_eq!(
            top,
            vec![
                AppMemory {
                    name: "b".into(),
                    mb: 900
                },
                AppMemory {
                    name: "a".into(),
                    mb: 300
                },
            ]
        );
    }
}
