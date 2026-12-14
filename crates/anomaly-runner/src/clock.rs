//! UTC calendar arithmetic for budget periods and run directory names,
//! without a date dependency.

use std::time::{SystemTime, UNIX_EPOCH};

/// A UTC timestamp with second precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcStamp {
    /// Year.
    pub year: i64,
    /// Month, 1 to 12.
    pub month: u32,
    /// Day of month, 1 to 31.
    pub day: u32,
    /// Seconds since midnight.
    pub secs: u32,
}

/// Civil date of a day count since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    // d is in 1..=31 and m in 1..=12 by construction.
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

impl UtcStamp {
    /// Timestamp for seconds since the Unix epoch.
    pub fn from_unix(secs: u64) -> Self {
        let days = i64::try_from(secs / 86_400).unwrap_or(i64::MAX / 2);
        let (year, month, day) = civil(days);
        UtcStamp {
            year,
            month,
            day,
            secs: u32::try_from(secs % 86_400).unwrap_or(0),
        }
    }

    /// The current time.
    pub fn now() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::from_unix(secs)
    }

    /// `YYYY-MM-DD`.
    pub fn day_key(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `YYYY-MM`.
    pub fn month_key(&self) -> String {
        format!("{:04}-{:02}", self.year, self.month)
    }

    /// `YYYYMMDDTHHMMSSZ`, sortable, for directory names.
    pub fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            self.year,
            self.month,
            self.day,
            self.secs / 3600,
            self.secs / 60 % 60,
            self.secs % 60
        )
    }

    /// RFC 3339, `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn rfc3339(&self) -> String {
        format!(
            "{}T{:02}:{:02}:{:02}Z",
            self.day_key(),
            self.secs / 3600,
            self.secs / 60 % 60,
            self.secs % 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        let t = UtcStamp::from_unix(0);
        assert_eq!(t.day_key(), "1970-01-01");
        // 2026-12-14T15:30:12Z
        let t = UtcStamp::from_unix(1_797_262_212);
        assert_eq!(t.rfc3339(), "2026-12-14T15:30:12Z");
        assert_eq!(t.compact(), "20261214T153012Z");
        assert_eq!(t.month_key(), "2026-12");
        // Leap day.
        assert_eq!(UtcStamp::from_unix(1_709_164_800).day_key(), "2024-02-29");
        assert_eq!(UtcStamp::from_unix(951_782_400).day_key(), "2000-02-29");
        assert!(UtcStamp::now().year >= 2026);
    }
}
