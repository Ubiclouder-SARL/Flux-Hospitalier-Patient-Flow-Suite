//! Small value types shared across the domain.

use std::fmt;
use std::str::FromStr;

use chrono::{Datelike, NaiveDate};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

/// A calendar date with no time zone.
///
/// A birth date is a *day*, not an instant, and the hospital reasons about ages
/// in whole years. Wrapping `NaiveDate` keeps that intent explicit and gives us
/// full control over the wire format (`YYYY-MM-DD`), which `chrono` does not
/// provide for its own date types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalDate(NaiveDate);

impl CalDate {
    /// Build from year, month and day. Returns `None` for impossible dates.
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        NaiveDate::from_ymd_opt(year, month, day).map(Self)
    }

    pub fn year(&self) -> i32 {
        self.0.year()
    }

    /// Day of the year (1..=366), used for birthday comparisons.
    pub fn ordinal(&self) -> u32 {
        self.0.ordinal()
    }

    pub fn naive(&self) -> NaiveDate {
        self.0
    }

    /// ISO-8601 representation.
    pub fn to_iso(&self) -> String {
        self.0.format("%Y-%m-%d").to_string()
    }
}

impl Serialize for CalDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_iso())
    }
}

impl<'de> Deserialize<'de> for CalDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = <&str as Deserialize>::deserialize(deserializer)?;
        CalDate::from_str(raw)
            .map_err(|_| de::Error::invalid_value(de::Unexpected::Str(raw), &"YYYY-MM-DD"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseDateError;

impl fmt::Display for ParseDateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected an ISO date in YYYY-MM-DD form")
    }
}

impl std::error::Error for ParseDateError {}

impl FromStr for CalDate {
    type Err = ParseDateError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
            .map(Self)
            .map_err(|_| ParseDateError)
    }
}

impl fmt::Display for CalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_iso())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let d = CalDate::from_ymd(1980, 3, 3).unwrap();
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(json, "\"1980-03-03\"");
        let back: CalDate = serde_json::from_str(&json).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn rejects_impossible_dates() {
        assert!(CalDate::from_ymd(2026, 2, 30).is_none());
        assert!(CalDate::from_str("2026-13-01").is_err());
        assert!(CalDate::from_str("not a date").is_err());
    }

    #[test]
    fn ordering_is_chronological() {
        let a = CalDate::from_ymd(2026, 1, 1).unwrap();
        let b = CalDate::from_ymd(2026, 12, 31).unwrap();
        assert!(a < b);
    }

    #[test]
    fn accepts_surrounding_whitespace() {
        assert_eq!(
            CalDate::from_str("  1980-03-03  ").unwrap(),
            CalDate::from_ymd(1980, 3, 3).unwrap()
        );
    }
}
