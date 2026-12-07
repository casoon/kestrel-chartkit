//! Prüft die deklarierten `extra`-Schlüssel (`IndicatorFacts::extras`) gegen tatsächliche Läufe.
//!
//! Jeder Bars-Eintrag läuft über mehrere gegensätzliche Serien. Für einen Eintrag mit Deklaration
//! gilt: Jeder ausgegebene Schlüssel ist deklariert, ein als `FromFirstOutput` deklarierter
//! Schlüssel steht auf jeder Ausgabe, ein als `Conditional` deklarierter erscheint mindestens
//! einmal. Ein Eintrag ohne Deklaration, der Schlüssel ausgibt, muss in `UNDECLARED` stehen; die
//! Liste darf nur kleiner werden (ein deklarierter Eintrag, der noch in ihr steht, schlägt fehl).

mod common;

use common::*;
use kestrel_chartkit::indicator::definition::OutputPresence;
use kestrel_chartkit::indicator::registry::{
    build_checked, catalog_of, output_extras, IndicatorInput,
};
use kestrel_chartkit::model::Bar;
use kestrel_chartkit::runner::run_batch;
use std::collections::{BTreeMap, BTreeSet};

/// Einträge, die `extra`-Schlüssel ausgeben, aber noch keine deklarieren (Plan 48).
const UNDECLARED: &[&str] = &[
    "anchored_vwap",
    "mama",
    "frama",
    "nadaraya_watson",
    "range_filter",
    "most",
    "ott",
    "halftrend",
    "ssl_channel",
    "lsma",
    "vwap",
    "trend_relationship",
    "ichimoku",
    "supertrend",
    "donchian",
    "keltner",
    "midas",
    "pmo",
    "smi",
    "trix",
    "tsi",
    "stochastic",
    "roc",
    "ppo",
    "elder_ray",
    "kst",
    "rvi",
    "bbtrend",
    "stoch_rsi",
    "cci",
    "mfi",
    "williams_r",
    "fisher_transform",
    "wavetrend",
    "cyber_cycle",
    "qqe",
    "squeeze_momentum",
    "chande_kroll",
    "adaptive_chandelier",
    "vix_fix",
    "cusum",
    "volatility_regime",
    "cycle_length",
    "variance_ratio",
    "ar1_half_life",
    "efi",
    "hires_volume_flow",
    "volume_profile",
    "tpo_profile",
    "money_flow_profile",
    "volume",
    "cvd",
    "klinger",
    "volume_flow_indicator",
    "volume_price_confirmation",
    "kestrel_vwap_regime",
    "order_block",
    "liquidity_fvg",
    "gap",
    "point_and_figure",
    "pivots_structure",
    "candle_classification",
    "zigzag",
    "pivot_sets",
    "bos_choch",
    "liquidity_sweeps",
    "zone_rejection",
    "double_pattern",
    "kestrel_bottom_formation",
    "pivot_divergence",
    "oscillator_pivot_divergence",
    "wavetrend_divergence",
    "stoch_rsi_divergence",
    "wyckoff",
    "trendlines",
    "kestrel_price_location",
    "opening_range",
    "period_midpoint",
    "kestrel_swing_structure",
    "fvg_fill",
    "chart_patterns",
    "harmonic_patterns",
    "setup_countdown",
    "narrow_range",
    "williams_fractals",
    "kestrel_flow_exhaustion",
    "kestrel_overextension_risk",
    "smoothed_supertrend",
    "kestrel_coil_release",
    "kestrel_compression_zones",
    "roc_context",
    "kestrel_tradability_filter",
    "kestrel_reaction_speed",
    "kestrel_market_state_chain",
    "kestrel_rsi_cycle_stats",
    "kestrel_price_average_relation",
    "kestrel_leg_conviction",
    "kestrel_trend_break_risk",
    "kestrel_sweep_reversal_score",
    "kestrel_equal_level_liquidity",
    "kestrel_leg_character",
    "kestrel_accumulation_phase",
    "kestrel_reversal_setup_score",
    "kestrel_structure_zones",
    "kestrel_structural_flow",
    "kestrel_trend_quality",
    "kestrel_buy_sell_pressure",
    "kestrel_multi_factor",
];

fn series() -> Vec<Vec<Bar>> {
    vec![
        generate_sine_bars(300, 100.0, 15.0, 30.0, 1000.0),
        generate_trend_bars(300, 100.0, 0.35, 1000.0),
        generate_trend_bars(300, 200.0, -0.35, 1000.0),
        generate_flat_spread_bars(300, 100.0, 0.5, 1000.0),
        generate_random_walk_bars(42, 300, 100.0, 0.0, 1.5, 1000.0),
    ]
}

/// Je Schlüssel: auf wie vielen Ausgaben er stand, und die Zahl aller Ausgaben.
fn observe(
    name: &str,
    defaults: &std::collections::HashMap<String, f64>,
) -> (BTreeMap<String, usize>, usize) {
    let mut keys: BTreeMap<String, usize> = BTreeMap::new();
    let mut outputs = 0;
    for bars in series() {
        let Ok(mut built) = build_checked(name, defaults) else {
            continue;
        };
        for entry in run_batch(built.as_mut(), &bars) {
            if let Some(output) = entry.output {
                outputs += 1;
                for key in output.extra.keys() {
                    *keys.entry(key.clone()).or_default() += 1;
                }
            }
        }
    }
    (keys, outputs)
}

#[test]
fn declared_extras_match_the_runs() {
    for entry in catalog_of(IndicatorInput::Bars) {
        let declared = output_extras(entry.name);
        let (seen, outputs) = observe(entry.name, &entry.default_params);
        if outputs == 0 {
            // Needs inputs the generic series do not carry (real volume, an anchor, ...): nothing
            // can be observed, so nothing can be held against a declaration.
            assert!(
                declared.is_empty(),
                "{} declares extras but gave no output",
                entry.name
            );
            continue;
        }

        if declared.is_empty() {
            assert_eq!(
                !seen.is_empty(),
                UNDECLARED.contains(&entry.name),
                "{}: emits {:?}; an entry that emits extra keys without declaring them belongs in \
                 UNDECLARED, and one that declares them (or emits none) does not",
                entry.name,
                seen.keys().collect::<Vec<_>>()
            );
            continue;
        }

        assert!(
            !UNDECLARED.contains(&entry.name),
            "{} declares its extras and must leave UNDECLARED",
            entry.name
        );
        let names: BTreeSet<&str> = declared.iter().map(|f| f.key).collect();
        assert_eq!(
            names.len(),
            declared.len(),
            "{}: a key is declared twice",
            entry.name
        );
        for key in seen.keys() {
            assert!(
                names.contains(key.as_str()),
                "{}: emits undeclared key `{key}`",
                entry.name
            );
        }
        for field in declared {
            let count = seen.get(field.key).copied().unwrap_or(0);
            match field.presence {
                OutputPresence::FromFirstOutput => assert_eq!(
                    count, outputs,
                    "{}: `{}` is declared on every output but stood on {count} of {outputs}",
                    entry.name, field.key
                ),
                OutputPresence::Conditional => assert!(
                    count > 0,
                    "{}: `{}` is declared conditional but never appeared",
                    entry.name,
                    field.key
                ),
            }
            assert!(
                !field.meaning.is_empty(),
                "{}: `{}` has no meaning",
                entry.name,
                field.key
            );
        }
    }
}
