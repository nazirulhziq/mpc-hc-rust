//! Shared primitives for the Rust rewrite of MPC-HC.
//!
//! Everything time-related in MPC-HC is millisecond based, so this crate keeps one
//! `TimeMs` type instead of scattered `i64`/`REFERENCE_TIME` (100 ns) values.

/// A media position or duration in milliseconds.
///
/// Negative values are only meaningful for "unknown" (`-1`) in a few MPC-HC code
/// paths; regular playback positions are non-negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TimeMs(pub i64);

impl TimeMs {
    pub const ZERO: TimeMs = TimeMs(0);
    pub const UNKNOWN: TimeMs = TimeMs(-1);

    pub const fn from_ms(ms: i64) -> Self {
        TimeMs(ms)
    }

    /// DirectShow `REFERENCE_TIME` (100 ns units) -> milliseconds.
    pub const fn from_reference_time(rt: i64) -> Self {
        TimeMs(rt / 10_000)
    }

    /// Milliseconds -> DirectShow `REFERENCE_TIME` (100 ns units).
    pub const fn as_reference_time(self) -> i64 {
        self.0 * 10_000
    }

    pub const fn as_ms(self) -> i64 {
        self.0
    }

    pub const fn is_unknown(self) -> bool {
        self.0 < 0
    }

    /// `HH:MM:SS` for the OSD / seek bar, clamping negatives to `00:00:00`.
    pub fn format_hms(self) -> String {
        let total = if self.0 < 0 { 0 } else { self.0 } / 1000;
        let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }
}

impl From<i64> for TimeMs {
    fn from(ms: i64) -> Self {
        TimeMs(ms)
    }
}

impl From<TimeMs> for i64 {
    fn from(t: TimeMs) -> Self {
        t.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_time_round_trip() {
        let t = TimeMs::from_reference_time(123_456_789);
        assert_eq!(t.as_ms(), 12_345);
        assert_eq!(t.as_reference_time(), 123_450_000);
    }

    #[test]
    fn format_hms_short_and_long() {
        assert_eq!(TimeMs(0).format_hms(), "00:00");
        assert_eq!(TimeMs(65_000).format_hms(), "01:05");
        assert_eq!(TimeMs(3_725_000).format_hms(), "1:02:05");
        assert_eq!(TimeMs::UNKNOWN.format_hms(), "00:00");
        assert!(TimeMs::UNKNOWN.is_unknown());
    }
}
