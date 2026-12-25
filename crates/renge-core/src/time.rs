//! Monotonic and wall-clock time types: `std::time`'s.

pub use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instant_is_monotonic() {
        let a = Instant::now();
        let b = Instant::now();
        assert!(b >= a);
    }

    #[test]
    fn system_time_after_unix_epoch() {
        let elapsed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX_EPOCH");
        assert!(elapsed.as_secs() > 0);
    }
}
