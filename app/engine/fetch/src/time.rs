//! Time and free disk space. The work gets them from outside, so that tests need
//! no waiting.

use std::fmt;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::Cancel;

pub trait Clock: Sync {
    /// Time since some fixed moment. Never goes back.
    fn now(&self) -> Duration;
    /// Returns early if the work is cancelled.
    fn wait(&self, time: Duration, cancel: &Cancel);
    /// A small random time, so that many PCs do not ask again at the same moment.
    fn jitter(&self) -> Duration;
}

#[derive(Clone, Copy, Debug)]
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        SystemClock(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait(&self, time: Duration, cancel: &Cancel) {
        let end = self.now().saturating_add(time);
        while !cancel.is_cancelled() {
            let left = end.saturating_sub(self.now());
            if left.is_zero() {
                return;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }

    fn jitter(&self) -> Duration {
        Duration::from_millis(RandomState::new().build_hasher().finish() % 500)
    }
}

/// Free space on the drive that holds a folder. The standard library can't tell, so
/// the app has to. `None` means unknown: the work goes on, and a full disk is still
/// reported when a write fails.
pub trait DiskSpace: Sync {
    fn free_bytes(&self, folder: &Path) -> Option<u64>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UnknownSpace;

impl DiskSpace for UnknownSpace {
    fn free_bytes(&self, _: &Path) -> Option<u64> {
        None
    }
}

/// A moment such as `2026-12-22T10:00:00Z`: RFC 3339, always UTC, whole seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct UtcTime {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a time such as 2026-12-22T10:00:00Z")]
pub struct BadTime;

impl UtcTime {
    /// Seconds since 1970. The year is at most 2999, so nothing here can overflow.
    pub fn unix_seconds(self) -> u64 {
        let leap = |y: u64| u64::from(y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)));
        let year = u64::from(self.year);
        let years: u64 = (1970..year).map(|y| 365 + leap(y)).sum();
        let months: u64 = (1..self.month).map(|month| u64::from(days_in(self.year, month))).sum();
        let days = years + months + u64::from(self.day.saturating_sub(1));
        ((days * 24 + u64::from(self.hour)) * 60 + u64::from(self.minute)) * 60 + u64::from(self.second)
    }
}

fn days_in(year: u16, month: u8) -> u8 {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    match month {
        2 => 28 + u8::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl FromStr for UtcTime {
    type Err = BadTime;

    fn from_str(text: &str) -> Result<Self, BadTime> {
        let shape = text.len() == 20
            && text.bytes().zip(*b"0000-00-00T00:00:00Z").all(|(b, want)| match want {
                b'0' => b.is_ascii_digit(),
                _ => b == want,
            });
        let part = |from: usize, to: usize| text.get(from..to).and_then(|n| n.parse::<u16>().ok());
        let small = |from: usize| part(from, from + 2).and_then(|n| u8::try_from(n).ok()).ok_or(BadTime);
        if !shape {
            return Err(BadTime);
        }
        let time = UtcTime {
            year: part(0, 4).ok_or(BadTime)?,
            month: small(5)?,
            day: small(8)?,
            hour: small(11)?,
            minute: small(14)?,
            second: small(17)?,
        };
        let ok = (1970..=2999).contains(&time.year)
            && (1..=12).contains(&time.month)
            && (1..=days_in(time.year, time.month)).contains(&time.day)
            && time.hour < 24
            && time.minute < 60
            && time.second < 60;
        if ok { Ok(time) } else { Err(BadTime) }
    }
}

impl TryFrom<String> for UtcTime {
    type Error = BadTime;

    fn try_from(text: String) -> Result<Self, BadTime> {
        text.parse()
    }
}

impl From<UtcTime> for String {
    fn from(time: UtcTime) -> String {
        time.to_string()
    }
}

impl fmt::Display for UtcTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let UtcTime { year, month, day, hour, minute, second } = self;
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_times() {
        let seconds = |text: &str| text.parse::<UtcTime>().unwrap().unix_seconds();
        assert_eq!(seconds("1970-01-01T00:00:00Z"), 0);
        assert_eq!(seconds("2000-03-01T00:00:00Z"), 951_868_800);
        assert_eq!(seconds("2024-02-29T12:30:05Z"), 1_709_209_805);
        let bad = ["", "2026-02-29T00:00:00Z", "2026-13-01T00:00:00Z", "2026-01-01 00:00:00Z", "2026-01-01T24:00:00Z"];
        for bad in bad {
            assert!(bad.parse::<UtcTime>().is_err(), "{bad}");
        }
        assert_eq!("2026-12-22T10:00:00Z".parse::<UtcTime>().unwrap().to_string(), "2026-12-22T10:00:00Z");
    }
}
