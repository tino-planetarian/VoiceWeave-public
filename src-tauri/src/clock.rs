//! Two small readings of time used all over the app.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

/// The wall clock in Unix seconds (0 when it is set before 1970).
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
