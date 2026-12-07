pub mod accumulation_phase;
pub mod adaptive_averages;
pub mod adaptive_chandelier;
pub mod adx;
pub mod alligator;
pub mod anchored_vwap;
pub mod atr;
pub mod bbtrend;
pub mod bollinger;
pub mod bop;
pub mod bos_choch;
pub mod bottom_formation;
pub mod buy_sell_pressure;
pub mod candle_classification;
pub mod cci;
pub mod chaikin_osc;
pub mod chande_kroll;
pub mod chandelier_exit;
pub mod chart_patterns;
pub mod choppiness;
pub mod coil_release;
pub mod compression_zones;
pub mod connors_rsi;
pub mod coppock;
pub mod correlation;
pub mod cusum;
pub mod cvd_intrabar;
pub mod definition;
pub mod divergence;
pub mod double_pattern;
pub mod dpo;
pub mod efficiency;
pub mod ehlers;
pub mod elliott;
pub mod envelope;
pub mod eom;
pub mod equal_level_liquidity;
pub(crate) mod exhaustion;
pub mod fisher_transform;
pub mod flow_exhaustion;
pub mod force_index;
pub mod fractal_dimension;
pub mod gap;
pub mod harmonics;
pub mod kas;
pub(crate) mod kernels;
pub mod kst;
pub mod leg_character;
pub mod leg_conviction;
pub mod liquidity_fvg;
pub mod liquidity_sweeps;
pub mod lsma;
pub mod macd;
pub mod market_state_chain;
pub mod market_structure_breaks;
pub mod mass_index;
pub mod mcginley;
pub mod mfi;
pub mod midas;
pub mod momentum_indicators;
pub mod momentum_oscillators;
pub mod money_flow_profile;
pub mod moving_averages;
pub mod multi_factor;
pub mod narrow_range;
pub mod nvi_pvi;
pub mod order_block;
pub mod other_input;
pub mod overextension_risk;
pub mod pair;
pub mod pair_regression;
pub mod params;
pub mod pattern_events;
pub mod pivot_divergence;
pub mod pivot_sets;
pub mod pivots_structure;
pub mod pmo;
pub mod point_and_figure;
pub mod price_average_relation;
pub mod price_levels;
pub mod pvt;
pub mod range_volatility;
pub mod rank_channel;
pub mod rci;
pub mod reaction_speed;
pub mod registry;
pub mod relative_strength;
pub mod relative_volatility;
pub mod return_statistics;
pub mod reversal_setup_score;
pub mod roc_context;
pub mod rolling_measures;
pub mod rsi;
pub mod rsi_cycle_stats;
pub mod rvat;
pub mod rvi;
pub mod settle;
pub mod setup_countdown;
pub mod smart_money_structure;
pub mod smi;
pub mod smoothed_supertrend;
pub mod smoothing;
pub mod source_mapped;
pub mod stoch_rsi;
pub mod structural_flow;
pub mod structure_zones;
pub mod sweep_reversal_score;
pub mod swing_structure;
pub mod t3;
pub mod tema;
pub mod tpo_profile;
pub mod tradability_filter;
pub mod trailing_lines;
pub mod trend_break_risk;
pub mod trend_quality;
pub mod trend_relationship;
pub mod trend_structural;
pub mod trendlines;
pub mod trix;
pub mod tsi;
pub mod twap;
pub mod ulcer;
pub mod unit;
pub mod vidya;
pub mod vix_fix;
pub mod volatility_indicators;
pub mod volatility_regime;
pub mod volume_flow;
pub mod volume_flow_hires;
pub mod volume_indicators;
pub mod volume_oscillators;
pub mod volume_profile;
pub mod volume_profile_extended;
pub mod volume_profile_persistent;
pub mod vortex;
pub mod vwap;
pub mod wavetrend;
pub mod williams_fractals;
pub mod williams_r;
pub mod wyckoff;
pub mod zigzag;
pub mod zigzag_advanced;
pub mod zone_rejection;
pub mod zscore;

pub use kernels::MARK_TOLERANCE;

use std::collections::HashMap;
use std::fmt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::artifact::Artifact;
use crate::model::{Bar, BarValidationError, SeriesCapabilities};

/// Output struct returned by an indicator on each processed Bar.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct IndicatorOutput {
    pub value: f64,
    pub secondary: Option<f64>,
    pub signal: Option<f64>,
    pub extra: HashMap<String, f64>,
    /// Machine-readable state label (e.g. "trending", "range", "spring"), replacing indicator-
    /// local string keys stuffed into `extra`.
    pub state: Option<String>,
    /// Human-readable explanation for the current `state`/`value`.
    pub reason: Option<String>,
    /// Typed result artifacts (pivots, zones, profiles, scenario progress) emitted this bar.
    pub artifacts: Vec<Artifact>,
    /// Which series this output was computed on, if the caller attached one via
    /// [`IndicatorOutput::with_capabilities`]. `None` by default: a result is only meaningful for
    /// the series it was computed on (session cut, roll/adjustment, provenance).
    /// [`crate::runner::run_batch_with_applicability`] sets this automatically from
    /// the `SeriesCapabilities` it already receives; plain [`crate::runner::run_batch`] and direct
    /// [`Indicator::on_bar`] calls leave it `None` since neither has a capabilities value to
    /// attach. This is the same field/pattern already used on `elliott::ImpulseValidation`/
    /// `CorrectionValidation` and `swing_structure::SwingStructureOutput`, generalized here so it
    /// covers every indicator behind the shared `Indicator`/`IndicatorOutput` trait (including
    /// `pivots_structure`/`zigzag`/`zigzag_advanced`/`pivot_sets`) instead of just those three
    /// hand-picked result types.
    pub series_capabilities: Option<SeriesCapabilities>,
}

impl IndicatorOutput {
    pub fn new(value: f64) -> Self {
        Self {
            value,
            secondary: None,
            signal: None,
            extra: HashMap::new(),
            state: None,
            reason: None,
            artifacts: Vec::new(),
            series_capabilities: None,
        }
    }

    pub fn with_secondary(mut self, secondary: f64) -> Self {
        self.secondary = Some(secondary);
        self
    }

    pub fn with_signal(mut self, signal: f64) -> Self {
        self.signal = Some(signal);
        self
    }

    pub fn with_extra(value: f64, extra: HashMap<String, f64>) -> Self {
        Self {
            value,
            secondary: None,
            signal: None,
            extra,
            state: None,
            reason: None,
            artifacts: Vec::new(),
            series_capabilities: None,
        }
    }

    pub fn with_state(mut self, state: impl Into<String>) -> Self {
        self.state = Some(state.into());
        self
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_artifact(mut self, artifact: impl Into<Artifact>) -> Self {
        self.artifacts.push(artifact.into());
        self
    }

    /// Tags this output with the series it was computed on. See
    /// [`IndicatorOutput::series_capabilities`] for why this matters.
    pub fn with_capabilities(mut self, capabilities: SeriesCapabilities) -> Self {
        self.series_capabilities = Some(capabilities);
        self
    }
}

/// Alert emitted by an indicator when a critical threshold or cross occurs.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct IndicatorAlert {
    pub kind: String,
    pub note: String,
    pub strength: f64,
}

impl IndicatorAlert {
    pub fn new(kind: impl Into<String>, note: impl Into<String>, strength: f64) -> Self {
        Self {
            kind: kind.into(),
            note: note.into(),
            strength,
        }
    }
}

/// Stärke eines Schwellen-Alarms: wie weit `excess` über die Schwelle hinausgeht, gemessen an
/// `scale`, begrenzt auf `0.0..=1.0`.
///
/// Vertrag für den Rand: Steht die Schwelle auf dem Nullpunkt (`scale == 0`, z. B. RSI mit
/// `oversold = 0`), gibt es keinen Maßstab. Dann ist die Stärke `1.0`, wenn die Schwelle
/// überschritten wurde (`excess > 0`), sonst `0.0` — genau das, was die Begrenzung für beliebig
/// kleines `scale` ergäbe. Ein Wert, der die Schwelle nur erreicht (`excess == 0`), hat wie bei
/// jeder anderen Schwelle die Stärke `0.0`; NaN entsteht nie aus `0 / 0`.
pub(crate) fn threshold_strength(excess: f64, scale: f64) -> f64 {
    let ratio = excess / scale;
    if ratio.is_nan() {
        0.0
    } else {
        ratio.clamp(0.0, 1.0)
    }
}

impl fmt::Display for IndicatorAlert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.note, self.kind)
    }
}

/// Conservative settling length for a chain of exponential smoothers.
///
/// `taus` are the time constants (`1/alpha`) of the smoothers a value passes through in series:
/// `(len + 1) / 2` for `Ema(len)`, `len` for `Rma(len)`. A start-up error shrinks like
/// `exp(-n / sum(taus))` up to a polynomial factor for cascades; `20 * sum(taus)` bars leave it
/// far below `1e-3` for price-like data.
pub(crate) fn settle_bars(taus: &[f64]) -> usize {
    (20.0 * taus.iter().sum::<f64>()).ceil() as usize
}

pub(crate) fn ema_tau(len: usize) -> f64 {
    (len as f64 + 1.0) / 2.0
}

/// Core trait implemented by all technical indicators.
pub trait Indicator: Send + Sync {
    fn name(&self) -> &str;
    fn warmup_period(&self) -> usize {
        0
    }
    /// Bars after which the influence of the start-up state (first-sample EMA seed, Wilder/RMA
    /// seed) on the published values has decayed below roughly `1e-3` on price-like data.
    ///
    /// Not the same as [`Indicator::warmup_period`], which is the first bar with a technically
    /// defined value. Cascaded smoothers are only seed-free long after that. The default is
    /// `warmup_period()`, i.e. no statement beyond it; cascade indicators override it. Counts
    /// bars from the first input bar, covers `value` and `extra["signal"]` (context lines
    /// excluded), and is a conservative bound, not the tightest one.
    fn convergence_period(&self) -> usize {
        self.warmup_period()
    }
    fn reset(&mut self);
    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput>;
    /// Validates a bar before forwarding it to [`Indicator::on_bar`].
    fn on_checked_bar(&mut self, bar: &Bar) -> Result<Option<IndicatorOutput>, BarValidationError> {
        bar.validate()?;
        Ok(self.on_bar(bar))
    }
    fn alerts(&self) -> Vec<IndicatorAlert> {
        Vec::new()
    }
}

/// Lets a boxed indicator (as returned by [`registry::build`]/[`registry::build_typed`]) be used
/// anywhere a concrete `Indicator` is expected, e.g. as the generic parameter of
/// [`source_mapped::SourceMapped`] or [`crate::graph::Leaf`].
impl<T: Indicator + ?Sized> Indicator for Box<T> {
    fn name(&self) -> &str {
        (**self).name()
    }
    fn warmup_period(&self) -> usize {
        (**self).warmup_period()
    }
    fn convergence_period(&self) -> usize {
        (**self).convergence_period()
    }
    fn reset(&mut self) {
        (**self).reset()
    }
    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        (**self).on_bar(bar)
    }
    fn on_checked_bar(&mut self, bar: &Bar) -> Result<Option<IndicatorOutput>, BarValidationError> {
        (**self).on_checked_bar(bar)
    }
    fn alerts(&self) -> Vec<IndicatorAlert> {
        (**self).alerts()
    }
}

#[cfg(test)]
mod threshold_strength_tests {
    use super::threshold_strength;

    /// Hand-derived: strength = excess / scale clamped to 0..=1; without a scale the strength is
    /// 1 when the threshold was exceeded and 0 when it was only reached.
    #[test]
    fn strength_is_the_clamped_ratio_with_a_defined_edge_at_zero_scale() {
        assert_eq!(threshold_strength(5.0, 20.0), 0.25);
        assert_eq!(threshold_strength(10.0, 40.0), 0.25);
        assert_eq!(threshold_strength(20.0, 20.0), 1.0);
        assert_eq!(threshold_strength(30.0, 20.0), 1.0); // beyond one scale: clamped
        assert_eq!(threshold_strength(0.0, 20.0), 0.0); // only reached
        assert_eq!(threshold_strength(-3.0, 20.0), 0.0); // not reached: clamped

        assert_eq!(threshold_strength(0.5, 0.0), 1.0); // exceeded without a scale
        assert_eq!(threshold_strength(1e-300, 0.0), 1.0);
        assert_eq!(threshold_strength(0.0, 0.0), 0.0); // 0 / 0 is not NaN
        assert_eq!(threshold_strength(-0.5, 0.0), 0.0);
    }
}
