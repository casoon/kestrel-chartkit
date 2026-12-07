use crate::indicator::definition::{IndicatorDefinition, ParamSpec};
use crate::indicator::{Indicator, IndicatorOutput};
use crate::model::Bar;
use std::fmt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

const DAY_SECONDS: i64 = 86_400;

/// Provider-neutral recurring trading session configuration.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SessionConfig {
    pub start_hour: u8,
    pub start_minute: u8,
    pub end_hour: u8,
    pub end_minute: u8,
    pub orb_duration_mins: u32,
    /// Fixed local-time offset from UTC. Named timezones and DST belong in a calendar adapter.
    pub utc_offset_seconds: i32,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            start_hour: 0,
            start_minute: 0,
            end_hour: 0,
            end_minute: 0,
            orb_duration_mins: 30,
            utc_offset_seconds: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionConfigError {
    InvalidStart,
    InvalidEnd,
    InvalidUtcOffset,
}

impl fmt::Display for SessionConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidStart => "session start must be a valid hour and minute",
            Self::InvalidEnd => "session end must be a valid hour and minute",
            Self::InvalidUtcOffset => "UTC offset must be less than 24 hours",
        })
    }
}

impl std::error::Error for SessionConfigError {}

impl SessionConfig {
    pub fn validate(&self) -> Result<(), SessionConfigError> {
        if self.start_hour > 23 || self.start_minute > 59 {
            return Err(SessionConfigError::InvalidStart);
        }
        if self.end_hour > 23 || self.end_minute > 59 {
            return Err(SessionConfigError::InvalidEnd);
        }
        if self.utc_offset_seconds.unsigned_abs() >= DAY_SECONDS as u32 {
            return Err(SessionConfigError::InvalidUtcOffset);
        }
        Ok(())
    }

    fn start_seconds(&self) -> i64 {
        i64::from(self.start_hour) * 3_600 + i64::from(self.start_minute) * 60
    }

    fn end_seconds(&self) -> i64 {
        i64::from(self.end_hour) * 3_600 + i64::from(self.end_minute) * 60
    }
}

/// Session membership and opening-range state for a stream of bars.
///
/// The session start and the opening range are separate: the first bar of a session marks the
/// session as started, but only bars whose opening timestamp falls inside the ORB window
/// (`orb_duration_mins` from the session open) contribute to the opening range. If the first bar
/// received for a session lies after that window (a late start, a data gap), the session has no
/// opening range and [`SessionTracker::orb_high`]/[`SessionTracker::orb_low`] stay `None`.
#[derive(Debug, Clone)]
pub struct SessionTracker {
    config: SessionConfig,
    orb_high: Option<f64>,
    orb_low: Option<f64>,
    session_open_ts: Option<i64>,
    in_session: bool,
    in_orb_window: bool,
    is_new_session_bar: bool,
}

impl SessionTracker {
    pub fn new(config: SessionConfig) -> Result<Self, SessionConfigError> {
        config.validate()?;
        Ok(Self {
            config,
            orb_high: None,
            orb_low: None,
            session_open_ts: None,
            in_session: false,
            in_orb_window: false,
            is_new_session_bar: false,
        })
    }

    pub fn reset(&mut self) {
        self.orb_high = None;
        self.orb_low = None;
        self.session_open_ts = None;
        self.in_session = false;
        self.in_orb_window = false;
        self.is_new_session_bar = false;
    }

    /// Processes a bar using its opening timestamp.
    pub fn on_bar(&mut self, bar: &Bar) {
        let local_timestamp = bar.timestamp + i64::from(self.config.utc_offset_seconds);
        let day = local_timestamp.div_euclid(DAY_SECONDS);
        let second_of_day = local_timestamp.rem_euclid(DAY_SECONDS);
        let start = self.config.start_seconds();
        let end = self.config.end_seconds();

        let session_start_day = if start == end {
            Some(day)
        } else if start < end {
            (second_of_day >= start && second_of_day < end).then_some(day)
        } else if second_of_day >= start {
            Some(day)
        } else if second_of_day < end {
            Some(day - 1)
        } else {
            None
        };

        let Some(session_start_day) = session_start_day else {
            self.in_session = false;
            self.in_orb_window = false;
            self.is_new_session_bar = false;
            return;
        };

        let session_open_local = session_start_day * DAY_SECONDS + start;
        let session_open_utc = session_open_local - i64::from(self.config.utc_offset_seconds);
        self.in_session = true;
        self.is_new_session_bar = self.session_open_ts != Some(session_open_utc);

        if self.is_new_session_bar {
            self.session_open_ts = Some(session_open_utc);
            self.orb_high = None;
            self.orb_low = None;
        }

        let elapsed = bar.timestamp - session_open_utc;
        self.in_orb_window =
            elapsed >= 0 && elapsed < i64::from(self.config.orb_duration_mins).saturating_mul(60);
        if self.in_orb_window {
            self.orb_high = Some(self.orb_high.unwrap_or(bar.high).max(bar.high));
            self.orb_low = Some(self.orb_low.unwrap_or(bar.low).min(bar.low));
        }
    }

    /// The configuration this tracker was built with.
    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    pub fn is_new_session(&self) -> bool {
        self.is_new_session_bar
    }

    pub fn in_session(&self) -> bool {
        self.in_session
    }

    pub fn session_open_timestamp(&self) -> Option<i64> {
        self.session_open_ts
    }

    pub fn orb_high(&self) -> Option<f64> {
        self.orb_high
    }

    pub fn orb_low(&self) -> Option<f64> {
        self.orb_low
    }

    pub fn in_orb_window(&self) -> bool {
        self.in_orb_window
    }

    /// Opening range width (`orb_high - orb_low`). Returns `None` if ORB has not formed.
    pub fn orb_range(&self) -> Option<f64> {
        match (self.orb_high, self.orb_low) {
            (Some(h), Some(l)) if h >= l => Some(h - l),
            _ => None,
        }
    }
}

/// The catalog entry `opening_range`: the high-low range of the first `orb_duration_mins` of each
/// session ([`SessionTracker`]) as an [`Indicator`]. `value` is the width of the range, `extra`
/// holds `orb_high`, `orb_low`, `in_orb_window` (1 while a bar still builds the range) and
/// `new_session` (1 on the first bar of a session). There is an output on every bar inside a
/// session once at least one bar of its opening window has been seen; a session whose first bar
/// arrives after the window has no range and no output. [`Indicator::reset`] starts over.
///
/// The first output comes with the first bar of a session, so it depends on the bar timestamps;
/// `warmup_period` is 1.
#[derive(Debug, Clone)]
pub struct OpeningRangeEngine {
    tracker: SessionTracker,
}

impl OpeningRangeEngine {
    pub fn new(config: SessionConfig) -> Result<Self, SessionConfigError> {
        Ok(Self {
            tracker: SessionTracker::new(config)?,
        })
    }
}

impl Indicator for OpeningRangeEngine {
    fn name(&self) -> &str {
        "opening_range"
    }

    fn warmup_period(&self) -> usize {
        1
    }

    fn reset(&mut self) {
        self.tracker.reset();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        self.tracker.on_bar(bar);
        if !self.tracker.in_session() {
            return None;
        }
        let range = self.tracker.orb_range()?;
        let mut output = IndicatorOutput::new(range);
        output
            .extra
            .insert("orb_high".to_string(), self.tracker.orb_high()?);
        output
            .extra
            .insert("orb_low".to_string(), self.tracker.orb_low()?);
        output.extra.insert(
            "in_orb_window".to_string(),
            f64::from(u8::from(self.tracker.in_orb_window())),
        );
        output.extra.insert(
            "new_session".to_string(),
            f64::from(u8::from(self.tracker.is_new_session())),
        );
        Some(output)
    }
}

/// Registry definition of `opening_range`.
pub const OPENING_RANGE_DEFINITION: IndicatorDefinition = IndicatorDefinition {
    name: "opening_range",
    aliases: &[],
    description: "Opening range of a recurring session: the width of the high-low range of its first orb_duration_mins as value, with orb_high, orb_low, in_orb_window and new_session as extras; start equal to end means a session of 24 hours; a session whose first bar opens after its opening window gives no output",
    params: &[
        ParamSpec::count("start_hour", 0, 0, 23).meaning("session start, hour of the local time"),
        ParamSpec::count("start_minute", 0, 0, 59).meaning("session start, minute"),
        ParamSpec::count("end_hour", 0, 0, 23)
            .meaning("session end (exclusive), hour; an end before the start is an overnight session"),
        ParamSpec::count("end_minute", 0, 0, 59).meaning("session end, minute"),
        ParamSpec::count("orb_duration_mins", 30, 1, 1440)
            .meaning("minutes from the session open whose bars build the range (by bar open time)"),
        ParamSpec::number("utc_offset_seconds", 0.0, -86399.0, 86399.0)
            .meaning("fixed local-time offset from UTC in whole seconds (a fraction is cut off)"),
    ],
    checks: &[],
    facts: crate::indicator::definition::IndicatorFacts::unitless()
        .non_negative()
        .range_dependent(),
    verification: crate::indicator::definition::Verification::Verified,
    build: |p| {
        let config = SessionConfig {
            start_hour: p.count("start_hour") as u8,
            start_minute: p.count("start_minute") as u8,
            end_hour: p.count("end_hour") as u8,
            end_minute: p.count("end_minute") as u8,
            orb_duration_mins: p.count("orb_duration_mins") as u32,
            utc_offset_seconds: p.number("utc_offset_seconds") as i32,
        };
        Ok(Box::new(OpeningRangeEngine::new(config).expect(
            "the parameter ranges are the valid ranges of a session",
        )))
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(timestamp: i64, high: f64, low: f64) -> Bar {
        Bar::new(timestamp, 100.0, high, low, 100.0, 1_000.0)
    }

    #[test]
    fn observes_end_and_orb_boundaries() {
        let mut tracker = SessionTracker::new(SessionConfig {
            start_hour: 14,
            start_minute: 30,
            end_hour: 21,
            end_minute: 0,
            orb_duration_mins: 30,
            utc_offset_seconds: 0,
        })
        .unwrap();

        tracker.on_bar(&bar(52_200, 105.0, 99.0));
        assert!(tracker.is_new_session());
        tracker.on_bar(&bar(53_100, 108.0, 98.0));
        assert_eq!(tracker.orb_high(), Some(108.0));
        tracker.on_bar(&bar(75_600, 110.0, 90.0));
        assert!(!tracker.in_session());
        assert!(!tracker.in_orb_window());
    }

    /// N20: the first bar arriving after the ORB window starts the session but must not form an
    /// opening range.
    #[test]
    fn late_first_bar_starts_session_without_opening_range() {
        let mut tracker = SessionTracker::new(SessionConfig {
            start_hour: 9,
            start_minute: 0,
            end_hour: 17,
            end_minute: 0,
            orb_duration_mins: 30,
            utc_offset_seconds: 0,
        })
        .unwrap();

        tracker.on_bar(&bar(12 * 3_600, 105.0, 99.0));
        assert!(tracker.in_session());
        assert!(tracker.is_new_session());
        assert_eq!(tracker.session_open_timestamp(), Some(9 * 3_600));
        assert!(!tracker.in_orb_window());
        assert_eq!(tracker.orb_high(), None);
        assert_eq!(tracker.orb_low(), None);
        assert_eq!(tracker.orb_range(), None);

        // The next session, observed from its open, forms its range again.
        tracker.on_bar(&bar(DAY_SECONDS + 9 * 3_600, 110.0, 101.0));
        assert_eq!(tracker.orb_high(), Some(110.0));
        assert_eq!(tracker.orb_low(), Some(101.0));
    }

    #[test]
    fn supports_overnight_sessions_and_fixed_offsets() {
        let mut tracker = SessionTracker::new(SessionConfig {
            start_hour: 22,
            start_minute: 0,
            end_hour: 2,
            end_minute: 0,
            orb_duration_mins: 60,
            utc_offset_seconds: 3_600,
        })
        .unwrap();

        tracker.on_bar(&bar(21 * 3_600, 105.0, 99.0)); // 22:00 local
        assert!(tracker.is_new_session());
        tracker.on_bar(&bar(24 * 3_600, 106.0, 98.0)); // 01:00 local next day
        assert!(tracker.in_session());
        assert!(!tracker.is_new_session());
        tracker.on_bar(&bar(25 * 3_600, 106.0, 98.0)); // 02:00 local, end-exclusive
        assert!(!tracker.in_session());
    }
}
