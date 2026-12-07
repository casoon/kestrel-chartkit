use kestrel_chartkit::engine::market_state::PlaybookState;
use kestrel_chartkit::model::{Bar, InstrumentMeta, MarketRegime};
use kestrel_chartkit::scoring::composite::{
    aggregate_subscores, aggregate_subscores_with_instrument,
};
use kestrel_chartkit::signal::{PermissionGrade, SignalDirection, SubScore, TriggerAction};
use std::collections::HashMap;

fn directional_subscores(score: f64) -> Vec<SubScore> {
    vec![
        SubScore {
            indicator: "rsi".to_string(),
            score,
            raw_value: 50.0,
            reason: None,
        },
        SubScore {
            indicator: "macd".to_string(),
            score,
            raw_value: score,
            reason: None,
        },
    ]
}

#[test]
fn test_m3_1_playbook_state_permission_grade_conversion() {
    let p_pref: PermissionGrade = PlaybookState::Preferred.into();
    assert_eq!(p_pref, PermissionGrade::ClearToTrade);

    let p_neut: PermissionGrade = PlaybookState::Neutral.into();
    assert_eq!(p_neut, PermissionGrade::Caution);

    let p_supp: PermissionGrade = PlaybookState::Suppressed.into();
    assert_eq!(p_supp, PermissionGrade::Veto);

    let p_not: PermissionGrade = PlaybookState::NotAllowed.into();
    assert_eq!(p_not, PermissionGrade::Veto);

    // Inverse conversion
    let s_clear: PlaybookState = PermissionGrade::ClearToTrade.into();
    assert_eq!(s_clear, PlaybookState::Preferred);
}

#[test]
fn test_m3_2_bullish_trigger_target_invalidation_generation() {
    let subscores = vec![
        SubScore {
            indicator: "rsi".to_string(),
            score: 0.8,
            raw_value: 25.0,
            reason: Some("RSI oversold reversal".to_string()),
        },
        SubScore {
            indicator: "macd".to_string(),
            score: 0.9,
            raw_value: 1.2,
            reason: Some("MACD bullish cross".to_string()),
        },
    ];

    let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);
    let composite = aggregate_subscores(
        subscores,
        None,
        MarketRegime::BullishExpansion,
        Vec::new(),
        Some(&bar),
        2.0, // ATR = 2.0
    );

    assert_eq!(composite.direction, SignalDirection::Bullish);
    assert_eq!(composite.permission, PermissionGrade::ClearToTrade);
    assert_eq!(composite.trigger, TriggerAction::Buy);

    // TargetZone: price + 2 * ATR = 100 + 4 = 104
    let target = composite.target_zone.expect("TargetZone expected");
    assert_eq!(target.price, 104.0);
    assert_eq!(target.reward_atr, 2.0);

    // InvalidationZone: price - 1.5 * ATR = 100 - 3 = 97
    let invalidation = composite
        .invalidation_zone
        .expect("InvalidationZone expected");
    assert_eq!(invalidation.price, 97.0);
    assert_eq!(invalidation.risk_atr, 1.5);

    // SetupDuration: max_bars = 20
    let duration = composite.setup_duration.expect("SetupDuration expected");
    assert_eq!(duration.max_bars, 20);
    assert_eq!(duration.elapsed_bars, 0);
}

#[test]
fn test_m3_3_bearish_trigger_and_zones() {
    let subscores = vec![
        SubScore {
            indicator: "rsi".to_string(),
            score: -0.85,
            raw_value: 78.0,
            reason: Some("RSI overbought reversal".to_string()),
        },
        SubScore {
            indicator: "macd".to_string(),
            score: -0.90,
            raw_value: -1.5,
            reason: Some("MACD bearish cross".to_string()),
        },
    ];

    let bar = Bar::new(1000, 200.0, 205.0, 195.0, 200.0, 1000.0);
    let composite = aggregate_subscores(
        subscores,
        None,
        MarketRegime::BearishExpansion,
        Vec::new(),
        Some(&bar),
        4.0, // ATR = 4.0
    );

    assert_eq!(composite.direction, SignalDirection::Bearish);
    assert_eq!(composite.permission, PermissionGrade::ClearToTrade);
    assert_eq!(composite.trigger, TriggerAction::Sell);

    // TargetZone: price - 2 * ATR = 200 - 8 = 192
    let target = composite.target_zone.expect("TargetZone expected");
    assert_eq!(target.price, 192.0);

    // InvalidationZone: price + 1.5 * ATR = 200 + 6 = 206
    let invalidation = composite
        .invalidation_zone
        .expect("InvalidationZone expected");
    assert_eq!(invalidation.price, 206.0);
}

#[test]
fn test_regime_gate_blocks_opposed_and_transition_entries() {
    let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);

    let cases = [
        (
            0.9,
            MarketRegime::BullishExpansion,
            PermissionGrade::ClearToTrade,
            TriggerAction::Buy,
        ),
        (
            0.9,
            MarketRegime::BearishExpansion,
            PermissionGrade::Veto,
            TriggerAction::Hold,
        ),
        (
            -0.9,
            MarketRegime::BearishExpansion,
            PermissionGrade::ClearToTrade,
            TriggerAction::Sell,
        ),
        (
            -0.9,
            MarketRegime::BullishExpansion,
            PermissionGrade::Veto,
            TriggerAction::Hold,
        ),
        (
            0.9,
            MarketRegime::Transition,
            PermissionGrade::Caution,
            TriggerAction::Hold,
        ),
        (
            0.9,
            MarketRegime::Consolidation,
            PermissionGrade::ClearToTrade,
            TriggerAction::Buy,
        ),
    ];

    for (score, regime, expected_permission, expected_trigger) in cases {
        let signal = aggregate_subscores(
            directional_subscores(score),
            None,
            regime,
            Vec::new(),
            Some(&bar),
            2.0,
        );
        assert_eq!(signal.permission, expected_permission, "regime: {regime:?}");
        assert_eq!(signal.trigger, expected_trigger, "regime: {regime:?}");
    }
}

#[test]
fn test_non_finite_inputs_do_not_escape_composite_boundary() {
    let invalid_bar = Bar::new(1000, f64::NAN, 105.0, 95.0, 100.0, 1000.0);
    let weights = HashMap::from([("rsi".to_string(), f64::INFINITY)]);
    let mut subscores = directional_subscores(0.9);
    subscores.push(SubScore {
        indicator: "invalid_score".to_string(),
        score: f64::NAN,
        raw_value: 1.0,
        reason: Some("must be discarded".to_string()),
    });
    subscores.push(SubScore {
        indicator: "invalid_raw".to_string(),
        score: 1.0,
        raw_value: f64::INFINITY,
        reason: Some("must be discarded".to_string()),
    });

    let signal = aggregate_subscores(
        subscores,
        Some(&weights),
        MarketRegime::BullishExpansion,
        Vec::new(),
        Some(&invalid_bar),
        f64::INFINITY,
    );

    assert!(signal.score.is_finite());
    assert!(signal.agreement.is_finite());
    assert!(signal.heat_score.is_finite());
    assert_eq!(signal.per_indicator.len(), 2);
    assert!(signal.target_zone.is_none());
    assert!(signal.invalidation_zone.is_none());
    assert!(signal.setup_duration.is_none());
    assert!(signal.risk_plan.is_none());
}

#[test]
fn test_non_finite_atr_uses_finite_price_fallback() {
    let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);
    let signal = aggregate_subscores(
        directional_subscores(0.9),
        None,
        MarketRegime::BullishExpansion,
        Vec::new(),
        Some(&bar),
        f64::INFINITY,
    );

    let risk = signal
        .risk_plan
        .expect("aligned signal should have geometry");
    assert!(risk.stop_loss.is_finite());
    assert!(risk.target_1.is_finite());
    assert!(risk.target_2.is_finite());
}

#[test]
fn test_neutral_signal_has_no_trade_geometry() {
    let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);
    let signal = aggregate_subscores(
        directional_subscores(0.0),
        None,
        MarketRegime::Consolidation,
        Vec::new(),
        Some(&bar),
        2.0,
    );

    assert_eq!(signal.direction, SignalDirection::Neutral);
    assert_eq!(signal.trigger, TriggerAction::Hold);
    assert_eq!(signal.permission, PermissionGrade::Veto);
    assert!(signal.target_zone.is_none());
    assert!(signal.invalidation_zone.is_none());
    assert!(signal.setup_duration.is_none());
    assert!(signal.risk_plan.is_none());
}

// --- `aggregate_subscores_with_instrument` (plan 54 / N30) -------------------------------------
//
// Hand derivation. Bar close 100, ATR 1.0, so the unrounded plan is (powers of two, exact in f64)
//   long : entry 100, stop 100 - 1.5 = 98.5,  target_1 101,  target_2 102,  ratio 2 / 1.5 = 4/3
//   short: entry 100, stop 100 + 1.5 = 101.5, target_1 99,   target_2 98,   ratio 2 / 1.5 = 4/3
// Tick rounding is `round(price / tick) * tick`, half away from zero.
//   tick 2: long  98.5 -> 49.25 -> 49 -> 98;   101 -> 50.5 -> 51 -> 102;  102 -> 102;  entry 100
//           short 101.5 -> 50.75 -> 51 -> 102;  99 -> 49.5 -> 50 -> 100;   98 -> 98;   entry 100
//           risk 2, reward 2, ratio 1 — different from the unrounded 4/3, so the ratio has to be
//           recomputed from the rounded prices.
//   tick 4: stop 98.5 -> 24.625 -> 25 -> 100 and 101.5 -> 25.375 -> 25 -> 100: the stop collapses
//           onto the entry (risk 0), the plan is untradable and is dropped.

fn tick(tick_size: f64) -> InstrumentMeta {
    InstrumentMeta {
        tick_size,
        ..InstrumentMeta::default()
    }
}

fn composite_with(
    regime: MarketRegime,
    score: f64,
    instrument: &InstrumentMeta,
) -> kestrel_chartkit::signal::CompositeSignal {
    let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);
    aggregate_subscores_with_instrument(
        directional_subscores(score),
        None,
        regime,
        Vec::new(),
        Some(&bar),
        1.0,
        instrument,
    )
}

#[test]
fn with_instrument_bullish_plan_is_rounded_and_ratio_recomputed() {
    let composite = composite_with(MarketRegime::BullishExpansion, 0.9, &tick(2.0));
    assert_eq!(composite.trigger, TriggerAction::Buy);

    let plan = composite.risk_plan.expect("valid rounded plan is kept");
    assert_eq!(plan.entry, 100.0);
    assert_eq!(plan.stop_loss, 98.0);
    assert_eq!(plan.target_1, 102.0);
    assert_eq!(plan.target_2, 102.0);
    assert_eq!(plan.risk_reward_ratio, 1.0);

    // The target/invalidation zones are not touched by the wrapper.
    assert_eq!(composite.target_zone.expect("zone").price, 102.0);
    assert_eq!(composite.invalidation_zone.expect("zone").price, 98.5);
}

#[test]
fn with_instrument_bearish_plan_is_rounded_and_ratio_recomputed() {
    let composite = composite_with(MarketRegime::BearishExpansion, -0.9, &tick(2.0));
    assert_eq!(composite.trigger, TriggerAction::Sell);

    let plan = composite.risk_plan.expect("valid rounded plan is kept");
    assert_eq!(plan.entry, 100.0);
    assert_eq!(plan.stop_loss, 102.0);
    assert_eq!(plan.target_1, 100.0);
    assert_eq!(plan.target_2, 98.0);
    assert_eq!(plan.risk_reward_ratio, 1.0);
}

#[test]
fn with_instrument_drops_a_plan_whose_stop_collapses_onto_the_entry() {
    for (regime, score, trigger) in [
        (MarketRegime::BullishExpansion, 0.9, TriggerAction::Buy),
        (MarketRegime::BearishExpansion, -0.9, TriggerAction::Sell),
    ] {
        let composite = composite_with(regime, score, &tick(4.0));
        // The trade signal itself is unchanged; only the untradable plan is withdrawn.
        assert_eq!(composite.trigger, trigger);
        assert_eq!(composite.risk_plan, None, "{trigger:?}");

        // Control: the unrounded aggregate has a plan, so the drop is due to the tick grid.
        let bar = Bar::new(1000, 100.0, 105.0, 95.0, 100.0, 1000.0);
        let raw = aggregate_subscores(
            directional_subscores(score),
            None,
            regime,
            Vec::new(),
            Some(&bar),
            1.0,
        );
        let plan = raw.risk_plan.expect("unrounded plan exists");
        assert_eq!(plan.stop_loss, if score > 0.0 { 98.5 } else { 101.5 });
    }
}

#[test]
fn with_instrument_without_a_trigger_has_no_plan_to_round() {
    // Neutral scores: no trigger, no plan, and the wrapper does not invent one.
    let composite = composite_with(MarketRegime::Consolidation, 0.0, &tick(2.0));
    assert_eq!(composite.trigger, TriggerAction::Hold);
    assert_eq!(composite.risk_plan, None);
}
