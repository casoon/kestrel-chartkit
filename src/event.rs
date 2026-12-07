//! Event and alert enrichment model.
//!
//! [`crate::indicator::IndicatorAlert`] stays a lightweight per-bar signal (kind/note/strength)
//! so every existing indicator keeps constructing it unchanged. [`AlertEvent`] is the layer a
//! runner/composition graph wraps around it once timestamp, instrument, and timeframe context is
//! known, adding a stable event ID, an explicit state phase, and deduplication support.

use std::collections::HashSet;
use std::fmt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::indicator::IndicatorAlert;
use crate::timeframe::Timeframe;

/// Lifecycle phase of a tracked setup/alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum EventPhase {
    Setup,
    Watch,
    Trigger,
    Invalidation,
    Expiry,
    TargetHit,
}

impl fmt::Display for EventPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            EventPhase::Setup => "setup",
            EventPhase::Watch => "watch",
            EventPhase::Trigger => "trigger",
            EventPhase::Invalidation => "invalidation",
            EventPhase::Expiry => "expiry",
            EventPhase::TargetHit => "target_hit",
        };
        f.write_str(s)
    }
}

/// An [`IndicatorAlert`] enriched with timestamp, instrument, timeframe, a stable event ID, and
/// an explicit lifecycle phase, suitable for deduplication and cross-bar tracking.
///
/// `instrument`, `timeframe` and `source` are private (with [`AlertEvent::instrument`]/
/// [`AlertEvent::timeframe`]/[`AlertEvent::source`] accessors) so that
/// [`AlertEvent::with_instrument`]/[`AlertEvent::with_timeframe`]/[`AlertEvent::with_source`]
/// are the only way to change them, guaranteeing `event_id` is
/// always recomputed from the complete, current identity context and can never go stale relative
/// to it — regardless of the order those builders are called in.
///
/// `timestamp`, `phase` and `alert` are public, so `event_id` is a snapshot taken when the event
/// was built: changing those fields afterwards does not update it. Identity therefore comes from
/// [`AlertEvent::identity_key`], which is computed from the current fields every time, and
/// [`AlertDeduplicator`] keys on that, not on the stored `event_id`. For an event that has not
/// been mutated the two are equal.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct AlertEvent {
    pub alert: IndicatorAlert,
    pub timestamp: i64,
    pub phase: EventPhase,
    instrument: Option<String>,
    timeframe: Option<Timeframe>,
    source: Option<String>,
    pub event_id: String,
}

/// Encodes `s` with an explicit byte-length prefix so that a delimiter character occurring inside
/// `s` (e.g. a `:` in an instrument or alert-kind name) cannot be mistaken for a component
/// boundary when concatenated with other encoded components.
fn encode_component(s: &str) -> String {
    format!("{}#{}", s.len(), s)
}

/// Computes the full identity-based event ID from every field that distinguishes one logical
/// event from another: instrument, timeframe, alert kind, lifecycle phase, and bar timestamp. A
/// missing instrument/timeframe is encoded as an explicit empty component (distinct from any
/// non-empty value), so "no instrument" is a stable, singular identity rather than being
/// indistinguishable from some in-band placeholder string.
///
/// A `source` (the consumer's stable name for the indicator instance that raised the alert) is
/// appended as a sixth component. An event without one keeps the five-component form it always
/// had, so IDs stored before `source` existed stay valid and cannot equal any sourced ID.
fn compute_event_id(
    kind: &str,
    phase: EventPhase,
    timestamp: i64,
    instrument: Option<&str>,
    timeframe: Option<Timeframe>,
    source: Option<&str>,
) -> String {
    let instrument_component = encode_component(instrument.unwrap_or(""));
    let timeframe_component =
        encode_component(&timeframe.map(|tf| tf.to_string()).unwrap_or_default());
    let kind_component = encode_component(kind);
    let phase_component = encode_component(&phase.to_string());
    let base = format!(
        "{instrument_component}:{timeframe_component}:{kind_component}:{phase_component}:{timestamp}"
    );
    match source {
        Some(source) => format!("{base}:{}", encode_component(source)),
        None => base,
    }
}

impl AlertEvent {
    /// Builds an event with a deterministic ID derived from the alert kind, phase, and timestamp
    /// (instrument/timeframe default to absent; attach them via [`AlertEvent::with_instrument`]/
    /// [`AlertEvent::with_timeframe`]), so re-emitting the same logical event on the same bar
    /// always yields the same ID.
    pub fn new(alert: IndicatorAlert, timestamp: i64, phase: EventPhase) -> Self {
        let event_id = compute_event_id(&alert.kind, phase, timestamp, None, None, None);
        Self {
            alert,
            timestamp,
            phase,
            instrument: None,
            timeframe: None,
            source: None,
            event_id,
        }
    }

    /// The identity of this event computed from its current instrument, timeframe, alert kind,
    /// phase and timestamp — the key [`AlertDeduplicator`] uses. Equal to `event_id` unless one of
    /// the public identity fields was changed after construction.
    pub fn identity_key(&self) -> String {
        compute_event_id(
            &self.alert.kind,
            self.phase,
            self.timestamp,
            self.instrument.as_deref(),
            self.timeframe,
            self.source.as_deref(),
        )
    }

    pub fn instrument(&self) -> Option<&str> {
        self.instrument.as_deref()
    }

    pub fn timeframe(&self) -> Option<Timeframe> {
        self.timeframe
    }

    /// The consumer-assigned identity of the indicator instance that raised the alert, if one
    /// was attached with [`AlertEvent::with_source`].
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }

    /// Attaches an instrument and recomputes `event_id` from the complete identity context, so
    /// two events that only differ by instrument never collide.
    pub fn with_instrument(mut self, instrument: impl Into<String>) -> Self {
        self.instrument = Some(instrument.into());
        self.event_id = compute_event_id(
            &self.alert.kind,
            self.phase,
            self.timestamp,
            self.instrument.as_deref(),
            self.timeframe,
            self.source.as_deref(),
        );
        self
    }

    /// Attaches the identity of the indicator instance that raised the alert and recomputes
    /// `event_id`, so two instances that raise the same alert kind on the same bar (RSI and MFI
    /// both raise `bull_extreme`; two RSI with different lengths do too) stay distinct events in
    /// one shared [`AlertDeduplicator`].
    ///
    /// The crate cannot name an instance for you: an indicator name does not tell two
    /// configurations apart, and a hash of the parameters would depend on how the consumer built
    /// them. Pass a stable label you own (`"rsi_14_3_3"`, a config key, a database id). The same
    /// instance must get the same label on every replay, or a replayed event is no longer
    /// recognised as a duplicate. An event without a source keeps the identity it had before
    /// this method existed.
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self.event_id = self.identity_key();
        self
    }

    /// Attaches a timeframe and recomputes `event_id` from the complete identity context, so two
    /// events that only differ by timeframe never collide.
    pub fn with_timeframe(mut self, timeframe: Timeframe) -> Self {
        self.timeframe = Some(timeframe);
        self.event_id = compute_event_id(
            &self.alert.kind,
            self.phase,
            self.timestamp,
            self.instrument.as_deref(),
            self.timeframe,
            self.source.as_deref(),
        );
        self
    }
}

/// Tracks event IDs already admitted so repeated recalculation (e.g. rollback/idempotent replay
/// of the same bar) does not re-emit duplicate alerts downstream.
#[derive(Debug, Clone, Default)]
pub struct AlertDeduplicator {
    seen: HashSet<String>,
}

impl AlertDeduplicator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` and records the event if its identity has not been seen before; returns
    /// `false` without side effects if it is a duplicate. The identity is
    /// [`AlertEvent::identity_key`], recomputed from the event's current fields, so an event
    /// whose public fields were changed after construction is not mistaken for its original.
    pub fn admit(&mut self, event: &AlertEvent) -> bool {
        self.seen.insert(event.identity_key())
    }

    pub fn reset(&mut self) {
        self.seen.clear();
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_alert_event_deterministic_id() {
        let alert = IndicatorAlert::new("cross_up", "RSI crossed above 70", 0.8);
        let event_a = AlertEvent::new(alert.clone(), 1_000, EventPhase::Trigger);
        let event_b = AlertEvent::new(alert, 1_000, EventPhase::Trigger);
        assert_eq!(event_a.event_id, event_b.event_id);
    }

    #[test]
    fn test_alert_event_builders() {
        let alert = IndicatorAlert::new("cross_up", "RSI crossed above 70", 0.8);
        let event = AlertEvent::new(alert, 1_000, EventPhase::Watch)
            .with_instrument("GENERIC")
            .with_timeframe(Timeframe::Minute(5));
        assert_eq!(event.instrument(), Some("GENERIC"));
        assert_eq!(event.timeframe(), Some(Timeframe::Minute(5)));
    }

    /// Finding 03: events that differ only by instrument must both be admitted by a shared
    /// deduplicator, not collide.
    #[test]
    fn test_event_id_distinguishes_instrument() {
        let alert = IndicatorAlert::new("cross_up", "crossed above trigger", 0.8);
        let dax = AlertEvent::new(alert.clone(), 1_700_000_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(5));
        let es = AlertEvent::new(alert, 1_700_000_000, EventPhase::Trigger)
            .with_instrument("ES")
            .with_timeframe(Timeframe::Minute(5));

        assert_ne!(dax.event_id, es.event_id);

        let mut dedup = AlertDeduplicator::new();
        assert!(dedup.admit(&dax));
        assert!(
            dedup.admit(&es),
            "same kind/phase/timestamp on a different instrument must not be treated as a duplicate"
        );
    }

    /// Finding 03: events that differ only by timeframe must both be admitted.
    #[test]
    fn test_event_id_distinguishes_timeframe() {
        let alert = IndicatorAlert::new("cross_up", "crossed above trigger", 0.8);
        let m5 = AlertEvent::new(alert.clone(), 1_700_000_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(5));
        let m15 = AlertEvent::new(alert, 1_700_000_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(15));

        assert_ne!(m5.event_id, m15.event_id);

        let mut dedup = AlertDeduplicator::new();
        assert!(dedup.admit(&m5));
        assert!(
            dedup.admit(&m15),
            "same instrument on a different timeframe must not be treated as a duplicate"
        );
    }

    /// A fully identical context (including instrument and timeframe) must still be deduplicated.
    #[test]
    fn test_event_id_same_full_context_is_duplicate() {
        let alert = IndicatorAlert::new("cross_up", "crossed above trigger", 0.8);
        let first = AlertEvent::new(alert.clone(), 1_700_000_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(5));
        let second = AlertEvent::new(alert, 1_700_000_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(5));

        assert_eq!(first.event_id, second.event_id);

        let mut dedup = AlertDeduplicator::new();
        assert!(dedup.admit(&first));
        assert!(!dedup.admit(&second));
    }

    /// The final ID must not depend on the order `with_instrument`/`with_timeframe` were called
    /// in.
    #[test]
    fn test_event_id_independent_of_builder_call_order() {
        let alert = IndicatorAlert::new("cross_up", "crossed above trigger", 0.8);
        let instrument_then_timeframe =
            AlertEvent::new(alert.clone(), 1_700_000_000, EventPhase::Trigger)
                .with_instrument("DAX")
                .with_timeframe(Timeframe::Minute(5));
        let timeframe_then_instrument = AlertEvent::new(alert, 1_700_000_000, EventPhase::Trigger)
            .with_timeframe(Timeframe::Minute(5))
            .with_instrument("DAX");

        assert_eq!(
            instrument_then_timeframe.event_id,
            timeframe_then_instrument.event_id
        );
    }

    /// A delimiter character occurring inside an instrument or alert-kind name must not create an
    /// ID collision with an otherwise-different event, since components are length-prefixed
    /// rather than joined with a bare separator.
    #[test]
    fn test_event_id_special_characters_do_not_collide() {
        // Without length-prefixing, instrument "A:B" + kind "C" could collide with instrument "A"
        // + kind "B:C" once joined with ':'.
        let alert_ab_c = IndicatorAlert::new("C", "note", 0.5);
        let event_1 =
            AlertEvent::new(alert_ab_c, 1_000, EventPhase::Trigger).with_instrument("A:B");

        let alert_b_c = IndicatorAlert::new("B:C", "note", 0.5);
        let event_2 = AlertEvent::new(alert_b_c, 1_000, EventPhase::Trigger).with_instrument("A");

        assert_ne!(event_1.event_id, event_2.event_id);
    }

    /// N23: mutating a public identity field after construction must not let the deduplicator
    /// drop the changed event as a duplicate of the original.
    #[test]
    fn test_dedup_uses_current_identity_fields() {
        let alert = IndicatorAlert::new("cross_up", "note", 0.8);
        let original = AlertEvent::new(alert, 1_000, EventPhase::Trigger).with_instrument("DAX");
        let mut dedup = AlertDeduplicator::new();
        assert!(dedup.admit(&original));

        let mut later = original.clone();
        later.timestamp = 1_060;
        assert!(dedup.admit(&later), "changed timestamp is a new event");

        let mut invalidated = original.clone();
        invalidated.phase = EventPhase::Invalidation;
        assert!(dedup.admit(&invalidated), "changed phase is a new event");

        let mut other_kind = original.clone();
        other_kind.alert.kind = "cross_down".to_string();
        assert!(
            dedup.admit(&other_kind),
            "changed alert kind is a new event"
        );

        assert!(!dedup.admit(&original.clone()));
        assert_eq!(original.identity_key(), original.event_id);
    }

    /// Plan 56: RSI and MFI both raise `bull_extreme` on the same bar; with a source each, a
    /// shared deduplicator admits both, and a replay of either is still dropped.
    #[test]
    fn test_source_keeps_different_instances_apart() {
        let alert = IndicatorAlert::new("bull_extreme", "oversold cross", 0.7);
        let make = |source: &str| {
            AlertEvent::new(alert.clone(), 3_660, EventPhase::Trigger)
                .with_instrument("DAX")
                .with_timeframe(Timeframe::Minute(5))
                .with_source(source)
        };
        let (rsi, mfi, rsi_long) = (make("rsi_14"), make("mfi_14"), make("rsi_21"));
        assert_eq!(rsi.source(), Some("rsi_14"));

        let mut dedup = AlertDeduplicator::new();
        assert!(dedup.admit(&rsi));
        assert!(dedup.admit(&mfi), "another indicator, same kind and bar");
        assert!(
            dedup.admit(&rsi_long),
            "another configuration of the same indicator"
        );
        assert!(!dedup.admit(&make("rsi_14")), "replay of the same instance");
        assert!(!dedup.admit(&make("mfi_14")));
        assert_eq!(dedup.len(), 3);
    }

    /// Plan 56: without a source the identity is exactly what it was before the field existed
    /// (hand-built: five length-prefixed components), and no sourced ID can equal it.
    #[test]
    fn test_event_without_source_keeps_its_stored_id() {
        let alert = IndicatorAlert::new("cross_up", "note", 0.8);
        let plain = AlertEvent::new(alert.clone(), 1_000, EventPhase::Trigger)
            .with_instrument("DAX")
            .with_timeframe(Timeframe::Minute(5));
        assert_eq!(plain.event_id, "3#DAX:2#5m:8#cross_up:7#trigger:1000");
        let sourced = plain.clone().with_source("");
        assert_ne!(sourced.event_id, plain.event_id);
        assert_eq!(sourced.event_id, format!("{}:0#", plain.event_id));
        assert_eq!(sourced.identity_key(), sourced.event_id);
    }

    /// A delimiter inside a source cannot move a component boundary.
    #[test]
    fn test_source_with_delimiters_does_not_collide() {
        let alert = IndicatorAlert::new("k", "n", 0.5);
        let a = AlertEvent::new(alert.clone(), 1, EventPhase::Setup).with_source("a:b");
        let b = AlertEvent::new(alert, 1, EventPhase::Setup).with_source("a");
        assert_ne!(a.event_id, b.event_id);
    }

    #[test]
    fn test_alert_deduplicator() {
        let alert = IndicatorAlert::new("cross_up", "RSI crossed above 70", 0.8);
        let event = AlertEvent::new(alert.clone(), 1_000, EventPhase::Trigger);
        let mut dedup = AlertDeduplicator::new();

        assert!(dedup.admit(&event));
        assert!(
            !dedup.admit(&event),
            "duplicate event must not be re-admitted"
        );
        assert_eq!(dedup.len(), 1);

        let other_bar = AlertEvent::new(alert, 1_060, EventPhase::Trigger);
        assert!(dedup.admit(&other_bar), "distinct timestamp is a new event");
        assert_eq!(dedup.len(), 2);

        dedup.reset();
        assert!(dedup.is_empty());
    }
}
