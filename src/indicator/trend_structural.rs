use std::collections::{HashMap, VecDeque};

use super::kernels::true_range;
use crate::indicator::{Indicator, IndicatorAlert, IndicatorOutput};
use crate::model::Bar;

/// Directional Movement Index: +DI and -DI over plain sums.
///
/// Per bar from the second one on, +DM, -DM and TR as in [`super::adx::Adx`]. Unlike the ADX they
/// are **summed** over the last `period` bars rather than Wilder-smoothed:
/// `+DI = 100 * sum(+DM) / sum(TR)`, `-DI = 100 * sum(-DM) / sum(TR)` (0 without range).
///
/// `value`: `+DI - -DI` — the difference of the two lines, **not** the directional index DX that
/// [`super::adx::Adx`] computes. `extra["plus_di"]` and `extra["minus_di"]` (each clamped to
/// `0..=100`) and `extra["di_diff"]`. Alerts fire when one line leads the other by more than 10.
///
/// First output: with the `period + 1`-th bar. [`Indicator::reset`] clears the windows.
pub struct DmiEngine {
    period: usize,
    prev_bar: Option<Bar>,
    plus_dms: VecDeque<f64>,
    minus_dms: VecDeque<f64>,
    trs: VecDeque<f64>,
    alerts: Vec<IndicatorAlert>,
}

impl DmiEngine {
    pub fn new(period: usize) -> Self {
        Self {
            period,
            prev_bar: None,
            plus_dms: VecDeque::new(),
            minus_dms: VecDeque::new(),
            trs: VecDeque::new(),
            alerts: Vec::new(),
        }
    }
}

impl Indicator for DmiEngine {
    fn name(&self) -> &str {
        "dmi"
    }

    fn warmup_period(&self) -> usize {
        self.period + 1
    }

    fn reset(&mut self) {
        self.prev_bar = None;
        self.plus_dms.clear();
        self.minus_dms.clear();
        self.trs.clear();
        self.alerts.clear();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        if let Some(ref prev) = self.prev_bar {
            let tr = true_range(bar, Some(prev.close));
            let up_move = bar.high - prev.high;
            let down_move = prev.low - bar.low;

            let plus_dm = if up_move > down_move && up_move > 0.0 {
                up_move
            } else {
                0.0
            };
            let minus_dm = if down_move > up_move && down_move > 0.0 {
                down_move
            } else {
                0.0
            };

            self.trs.push_back(tr);
            self.plus_dms.push_back(plus_dm);
            self.minus_dms.push_back(minus_dm);

            if self.trs.len() > self.period {
                self.trs.pop_front();
                self.plus_dms.pop_front();
                self.minus_dms.pop_front();
            }
        }
        self.prev_bar = Some(bar.clone());

        self.alerts.clear();
        if self.trs.len() < self.period {
            return None;
        }

        let sum_tr: f64 = self.trs.iter().sum();
        let sum_plus_dm: f64 = self.plus_dms.iter().sum();
        let sum_minus_dm: f64 = self.minus_dms.iter().sum();

        let plus_di = if sum_tr > 0.0 {
            (sum_plus_dm / sum_tr) * 100.0
        } else {
            0.0
        };
        let minus_di = if sum_tr > 0.0 {
            (sum_minus_dm / sum_tr) * 100.0
        } else {
            0.0
        };

        let mut extra = HashMap::new();
        extra.insert("plus_di".to_string(), plus_di.clamp(0.0, 100.0));
        extra.insert("minus_di".to_string(), minus_di.clamp(0.0, 100.0));
        extra.insert("di_diff".to_string(), plus_di - minus_di);

        if plus_di > minus_di + 10.0 {
            self.alerts.push(IndicatorAlert::new(
                "dmi_bullish_dominance",
                format!("+DI dominates -DI ({:.1} vs {:.1})", plus_di, minus_di),
                0.80,
            ));
        } else if minus_di > plus_di + 10.0 {
            self.alerts.push(IndicatorAlert::new(
                "dmi_bearish_dominance",
                format!("-DI dominates +DI ({:.1} vs {:.1})", minus_di, plus_di),
                0.80,
            ));
        }

        Some(IndicatorOutput::with_extra(plus_di - minus_di, extra))
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        self.alerts.clone()
    }
}

/// Aroon: how recently the highest high and the lowest low of the last `period + 1` bars
/// occurred.
///
/// Within the window the most recent bar holding the highest high respectively the lowest low
/// counts (ties go to the later bar). With `bars_since` its distance from the current bar,
/// `Aroon Up = (period - bars_since_high) / period * 100`, `Aroon Down` likewise for the low, and
/// the oscillator is `Up - Down`.
///
/// `value`: the oscillator; `extra["aroon_up"]`, `extra["aroon_down"]` (clamped to `0..=100`) and
/// `extra["oscillator"]`. First output: with the `period + 1`-th bar. [`Indicator::reset`] clears
/// the window.
pub struct AroonEngine {
    period: usize,
    bars: VecDeque<Bar>,
    alerts: Vec<IndicatorAlert>,
}

impl AroonEngine {
    pub fn new(period: usize) -> Self {
        Self {
            period,
            bars: VecDeque::new(),
            alerts: Vec::new(),
        }
    }
}

impl Indicator for AroonEngine {
    fn name(&self) -> &str {
        "aroon"
    }

    fn warmup_period(&self) -> usize {
        self.period + 1
    }

    fn reset(&mut self) {
        self.bars.clear();
        self.alerts.clear();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        self.bars.push_back(bar.clone());
        if self.bars.len() > self.period + 1 {
            self.bars.pop_front();
        }

        self.alerts.clear();
        if self.bars.len() < self.period + 1 {
            return None;
        }

        let mut high_idx = 0usize;
        let mut max_high = f64::MIN;
        let mut low_idx = 0usize;
        let mut min_low = f64::MAX;

        for (i, b) in self.bars.iter().enumerate() {
            if b.high >= max_high {
                max_high = b.high;
                high_idx = i;
            }
            if b.low <= min_low {
                min_low = b.low;
                low_idx = i;
            }
        }

        let bars_since_high = self.period - high_idx;
        let bars_since_low = self.period - low_idx;

        let aroon_up = ((self.period - bars_since_high) as f64 / self.period as f64) * 100.0;
        let aroon_down = ((self.period - bars_since_low) as f64 / self.period as f64) * 100.0;
        let oscillator = aroon_up - aroon_down;

        let mut extra = HashMap::new();
        extra.insert("aroon_up".to_string(), aroon_up.clamp(0.0, 100.0));
        extra.insert("aroon_down".to_string(), aroon_down.clamp(0.0, 100.0));
        extra.insert("oscillator".to_string(), oscillator.clamp(-100.0, 100.0));

        Some(IndicatorOutput::with_extra(oscillator, extra))
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        self.alerts.clone()
    }
}

/// Parabolic SAR.
///
/// Starts long on the first bar with `SAR = low`, `EP = high`, `AF = step`, and publishes that
/// first SAR. On every following bar the next SAR is `SAR + AF * (EP - SAR)`, and Wilder's order
/// applies:
///
/// 1. **Hold first.** Long: the SAR may not rise into the price range of the two previous bars, so
///    it is capped at the lower of their lows. Short: floored at the higher of their highs. On the
///    second bar only one previous bar exists and it counts for both.
/// 2. **Then test the reversal against the held SAR.** Long: a low below it reverses to short — the
///    SAR becomes the EP, the EP this bar's low, and `AF = step`. Otherwise a new high moves the
///    EP and raises `AF` by `step` up to `max_step`. Short: symmetric, with highs and lows swapped.
///
/// Comparisons are strict: a low equal to the held SAR (long) or a high equal to it (short) does not
/// reverse. The hold applies on every bar, with or without a reversal, so it also changes values
/// on bars that do not reverse. After a reversal the SAR is the previous EP; it is not capped by the
/// current bar's extreme, so it can lie inside the current bar's range.
///
/// The start direction is long, so the first bars are not mirror images of a short start; the
/// difference ends with the first reversal, which resets all state.
///
/// `value`: the SAR; `extra["is_long"]` (`1`/`0`) and `extra["af"]`. First output: with the first
/// bar. [`Indicator::reset`] returns to the long start.
pub struct ParabolicSarEngine {
    step: f64,
    max_step: f64,
    is_long: bool,
    sar: f64,
    ep: f64,
    af: f64,
    prev_bar: Option<Bar>,
    prev2_bar: Option<Bar>,
    alerts: Vec<IndicatorAlert>,
}

impl ParabolicSarEngine {
    pub fn new(step: f64, max_step: f64) -> Self {
        Self {
            step,
            max_step,
            is_long: true,
            sar: 0.0,
            ep: 0.0,
            af: step,
            prev_bar: None,
            prev2_bar: None,
            alerts: Vec::new(),
        }
    }
}

impl ParabolicSarEngine {
    /// The SAR with its documented fields, the same on every bar including the first.
    fn output(&self) -> IndicatorOutput {
        let mut extra = HashMap::new();
        extra.insert("is_long".to_string(), if self.is_long { 1.0 } else { 0.0 });
        extra.insert("af".to_string(), self.af);
        IndicatorOutput::with_extra(self.sar, extra)
    }
}

impl Indicator for ParabolicSarEngine {
    fn name(&self) -> &str {
        "parabolic_sar"
    }

    fn warmup_period(&self) -> usize {
        1
    }

    fn reset(&mut self) {
        self.is_long = true;
        self.sar = 0.0;
        self.ep = 0.0;
        self.af = self.step;
        self.prev_bar = None;
        self.prev2_bar = None;
        self.alerts.clear();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        self.alerts.clear();
        let Some(prev) = self.prev_bar.clone() else {
            self.prev_bar = Some(bar.clone());
            self.sar = bar.low;
            self.ep = bar.high;
            return Some(self.output());
        };
        let prev2 = self.prev2_bar.as_ref().unwrap_or(&prev);
        let mut next_sar = self.sar + self.af * (self.ep - self.sar);

        if self.is_long {
            next_sar = next_sar.min(prev.low).min(prev2.low);
            if bar.low < next_sar {
                self.is_long = false;
                next_sar = self.ep;
                self.ep = bar.low;
                self.af = self.step;
                self.alerts.push(IndicatorAlert::new(
                    "psar_reversal_bearish",
                    format!("PSAR Bearish Reversal (${:.2})", next_sar),
                    0.85,
                ));
            } else {
                if bar.high > self.ep {
                    self.ep = bar.high;
                    self.af = (self.af + self.step).min(self.max_step);
                }
            }
        } else {
            next_sar = next_sar.max(prev.high).max(prev2.high);
            if bar.high > next_sar {
                self.is_long = true;
                next_sar = self.ep;
                self.ep = bar.high;
                self.af = self.step;
                self.alerts.push(IndicatorAlert::new(
                    "psar_reversal_bullish",
                    format!("PSAR Bullish Reversal (${:.2})", next_sar),
                    0.85,
                ));
            } else {
                if bar.low < self.ep {
                    self.ep = bar.low;
                    self.af = (self.af + self.step).min(self.max_step);
                }
            }
        }

        self.sar = next_sar;
        self.prev2_bar = Some(prev);
        self.prev_bar = Some(bar.clone());
        Some(self.output())
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        self.alerts.clone()
    }
}

/// Supertrend: a trailing band that flips with the close.
///
/// `ATR` is the **plain mean** of the last `period` true ranges (the first `high - low`), not a
/// Wilder average. Basic bands are `(high + low) / 2 ± multiplier * ATR`. A final band only moves
/// against the trend when the previous close crossed it: the upper band takes the new basic value
/// if that is lower or the previous close was above the old band, the lower band if it is higher or
/// the previous close was below. The trend starts up and flips when the close falls below the final
/// lower band (in an uptrend) or rises above the final upper band (in a downtrend).
///
/// `value`: the lower band in an uptrend, the upper band in a downtrend; `extra["trend"]`
/// (`1`/`-1`), `extra["upper"]`, `extra["lower"]`. First output: with the `period`-th bar.
/// [`Indicator::reset`] clears the window and the bands.
pub struct SupertrendEngine {
    period: usize,
    multiplier: f64,
    trs: VecDeque<f64>,
    prev_close: Option<f64>,
    trend: i32, // 1 = Bullish, -1 = Bearish
    upper_band: f64,
    lower_band: f64,
    supertrend: f64,
    alerts: Vec<IndicatorAlert>,
}

impl SupertrendEngine {
    pub fn new(period: usize, multiplier: f64) -> Self {
        Self {
            period,
            multiplier,
            trs: VecDeque::new(),
            prev_close: None,
            trend: 1,
            upper_band: 0.0,
            lower_band: 0.0,
            supertrend: 0.0,
            alerts: Vec::new(),
        }
    }
}

impl Indicator for SupertrendEngine {
    fn name(&self) -> &str {
        "supertrend"
    }

    fn warmup_period(&self) -> usize {
        self.period
    }

    fn reset(&mut self) {
        self.trs.clear();
        self.prev_close = None;
        self.trend = 1;
        self.upper_band = 0.0;
        self.lower_band = 0.0;
        self.supertrend = 0.0;
        self.alerts.clear();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        let tr = true_range(bar, self.prev_close);

        self.trs.push_back(tr);
        if self.trs.len() > self.period {
            self.trs.pop_front();
        }

        self.alerts.clear();
        if self.trs.len() < self.period {
            self.prev_close = Some(bar.close);
            return None;
        }

        let atr = self.trs.iter().sum::<f64>() / self.period as f64;
        let hl2 = (bar.high + bar.low) / 2.0;

        let basic_upper = hl2 + self.multiplier * atr;
        let basic_lower = hl2 - self.multiplier * atr;

        let prev_close = self.prev_close.unwrap_or(bar.close);

        let final_upper = if basic_upper < self.upper_band || prev_close > self.upper_band {
            basic_upper
        } else {
            self.upper_band
        };

        let final_lower = if basic_lower > self.lower_band || prev_close < self.lower_band {
            basic_lower
        } else {
            self.lower_band
        };

        let prev_trend = self.trend;
        if self.trend == 1 && bar.close < final_lower {
            self.trend = -1;
        } else if self.trend == -1 && bar.close > final_upper {
            self.trend = 1;
        }

        self.upper_band = final_upper;
        self.lower_band = final_lower;
        self.supertrend = if self.trend == 1 {
            final_lower
        } else {
            final_upper
        };
        self.prev_close = Some(bar.close);

        if self.trend != prev_trend {
            if self.trend == 1 {
                self.alerts.push(IndicatorAlert::new(
                    "supertrend_bullish",
                    format!("Supertrend Bullish Flip (${:.2})", self.supertrend),
                    0.90,
                ));
            } else {
                self.alerts.push(IndicatorAlert::new(
                    "supertrend_bearish",
                    format!("Supertrend Bearish Flip (${:.2})", self.supertrend),
                    0.90,
                ));
            }
        }

        let mut extra = HashMap::new();
        extra.insert("trend".to_string(), self.trend as f64);
        extra.insert("upper".to_string(), final_upper);
        extra.insert("lower".to_string(), final_lower);

        Some(IndicatorOutput::with_extra(self.supertrend, extra))
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        self.alerts.clone()
    }
}

/// Ichimoku Kinko Hyo: tenkan-sen, kijun-sen and the two cloud spans.
///
/// A line's value is the midpoint of the highest high and the lowest low over its window:
/// `tenkan` over `tenkan_p` bars, `kijun` over `kijun_p`, `senkou_b` over `senkou_b_p`, and
/// `senkou_a = (tenkan + kijun) / 2`. The spans are published **unshifted**, on the bar they are
/// computed for; drawing them `kijun_p` bars ahead, as the cloud is usually shown, is left to the
/// consumer. There is no chikou span.
///
/// `value`: `tenkan - kijun`; `extra` carries all four lines. First output: with the
/// `senkou_b_p`-th bar. [`Indicator::reset`] clears the window.
pub struct IchimokuEngine {
    tenkan_p: usize,
    kijun_p: usize,
    senkou_b_p: usize,
    bars: VecDeque<Bar>,
    alerts: Vec<IndicatorAlert>,
}

impl IchimokuEngine {
    pub fn new(tenkan_p: usize, kijun_p: usize, senkou_b_p: usize) -> Self {
        Self {
            tenkan_p,
            kijun_p,
            senkou_b_p,
            bars: VecDeque::new(),
            alerts: Vec::new(),
        }
    }
}

impl Indicator for IchimokuEngine {
    fn name(&self) -> &str {
        "ichimoku"
    }

    fn warmup_period(&self) -> usize {
        self.senkou_b_p
    }

    fn reset(&mut self) {
        self.bars.clear();
        self.alerts.clear();
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        self.bars.push_back(bar.clone());
        if self.bars.len() > self.senkou_b_p {
            self.bars.pop_front();
        }

        self.alerts.clear();
        if self.bars.len() < self.senkou_b_p {
            return None;
        }

        let calc_midpoint = |slice: &[Bar]| -> f64 {
            let h = slice.iter().map(|b| b.high).fold(f64::MIN, f64::max);
            let l = slice.iter().map(|b| b.low).fold(f64::MAX, f64::min);
            (h + l) / 2.0
        };

        self.bars.make_contiguous();
        let slice = self.bars.as_slices().0;
        let len = slice.len();
        let tenkan = calc_midpoint(&slice[len - self.tenkan_p..]);
        let kijun = calc_midpoint(&slice[len - self.kijun_p..]);
        let senkou_a = (tenkan + kijun) / 2.0;
        let senkou_b = calc_midpoint(slice);

        let mut extra = HashMap::new();
        extra.insert("tenkan".to_string(), tenkan);
        extra.insert("kijun".to_string(), kijun);
        extra.insert("senkou_a".to_string(), senkou_a);
        extra.insert("senkou_b".to_string(), senkou_b);

        if bar.close > senkou_a && bar.close > senkou_b {
            self.alerts.push(IndicatorAlert::new(
                "ichimoku_above_cloud",
                format!(
                    "Price Above Ichimoku Cloud (SpanA ${:.2}, SpanB ${:.2})",
                    senkou_a, senkou_b
                ),
                0.85,
            ));
        } else if bar.close < senkou_a && bar.close < senkou_b {
            self.alerts.push(IndicatorAlert::new(
                "ichimoku_below_cloud",
                format!(
                    "Price Below Ichimoku Cloud (SpanA ${:.2}, SpanB ${:.2})",
                    senkou_a, senkou_b
                ),
                0.85,
            ));
        }

        Some(IndicatorOutput::with_extra(tenkan - kijun, extra))
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        self.alerts.clone()
    }
}

pub const DMI_DEFINITION: super::definition::IndicatorDefinition =
    super::definition::IndicatorDefinition {
        name: "dmi",
        aliases: &[],
        description: "Directional Movement Index (+DI / -DI)",
        params: &[super::definition::ParamSpec::count("period", 14, 1, 10000)
            .meaning("bars in the Wilder smoothing of the directional movement")],
        checks: &[],
        facts: super::definition::IndicatorFacts::ratio()
            .bounded(-100.0, 100.0)
            .range_dependent()
            .extras(&[
                super::definition::OutputField::always(
                    "plus_di",
                    super::unit::IndicatorUnit::Ratio,
                    "+DI, clamped to 0..=100",
                ),
                super::definition::OutputField::always(
                    "minus_di",
                    super::unit::IndicatorUnit::Ratio,
                    "-DI, clamped to 0..=100",
                ),
                super::definition::OutputField::always(
                    "di_diff",
                    super::unit::IndicatorUnit::Ratio,
                    "+DI minus -DI",
                ),
            ]),
        verification: super::definition::Verification::Verified,
        build: |p| Ok(Box::new(DmiEngine::new(p.count("period")))),
    };

pub const AROON_DEFINITION: super::definition::IndicatorDefinition =
    super::definition::IndicatorDefinition {
        name: "aroon",
        aliases: &[],
        description: "Aroon Indicator (Up, Down, Oscillator)",
        params: &[super::definition::ParamSpec::count("period", 14, 1, 10000)
            .meaning("bars searched for the latest high and low")],
        checks: &[],
        facts: super::definition::IndicatorFacts::ratio()
            .bounded(-100.0, 100.0)
            .range_dependent()
            .extras(&[
                super::definition::OutputField::always(
                    "aroon_up",
                    super::unit::IndicatorUnit::Ratio,
                    "Aroon up, clamped to 0..=100",
                ),
                super::definition::OutputField::always(
                    "aroon_down",
                    super::unit::IndicatorUnit::Ratio,
                    "Aroon down, clamped to 0..=100",
                ),
                super::definition::OutputField::always(
                    "oscillator",
                    super::unit::IndicatorUnit::Ratio,
                    "Aroon up minus down, clamped to -100..=100",
                ),
            ]),
        verification: super::definition::Verification::Verified,
        build: |p| Ok(Box::new(AroonEngine::new(p.count("period")))),
    };

pub const PARABOLIC_SAR_DEFINITION: super::definition::IndicatorDefinition =
    super::definition::IndicatorDefinition {
        name: "parabolic_sar",
        aliases: &[],
        description: "Parabolic SAR",
        params: &[
            super::definition::ParamSpec::number("step", 0.02, 0.001, 1.0)
                .meaning("start and increment of the acceleration factor"),
            super::definition::ParamSpec::number("max_step", 0.20, 0.001, 1.0)
                .meaning("cap of the acceleration factor"),
        ],
        checks: &[],
        facts: super::definition::IndicatorFacts::price()
            .range_dependent()
            .extras(&[
                super::definition::OutputField::always(
                    "is_long",
                    super::unit::IndicatorUnit::Unitless,
                    "1 while the SAR trails below price (long), 0 above",
                ),
                super::definition::OutputField::always(
                    "af",
                    super::unit::IndicatorUnit::Unitless,
                    "the current acceleration factor",
                ),
            ]),
        verification: super::definition::Verification::Verified,
        build: |p| {
            let (step, max_step) = (p.number("step"), p.number("max_step"));
            if step > max_step {
                return Err(super::registry::RegistryError::InvalidParameter {
                    parameter: "step".to_string(),
                    value: step,
                    reason: "step must not exceed max_step".to_string(),
                });
            }
            Ok(Box::new(ParabolicSarEngine::new(step, max_step)))
        },
    };

pub const SUPERTREND_DEFINITION: super::definition::IndicatorDefinition =
    super::definition::IndicatorDefinition {
        name: "supertrend",
        aliases: &[],
        description: "Supertrend ATR Trailing Stop",
        params: &[
            super::definition::ParamSpec::count("period", 10, 1, 10000).meaning("bars in the ATR"),
            super::definition::ParamSpec::number("multiplier", 3.0, 0.01, 100.0)
                .meaning("band distance from hl2, in ATRs"),
        ],
        checks: &[],
        facts: super::definition::IndicatorFacts::price().range_dependent(),
        verification: super::definition::Verification::Verified,
        build: |p| {
            Ok(Box::new(SupertrendEngine::new(
                p.count("period"),
                p.number("multiplier"),
            )))
        },
    };

pub const ICHIMOKU_DEFINITION: super::definition::IndicatorDefinition =
    super::definition::IndicatorDefinition {
        name: "ichimoku",
        aliases: &[],
        description: "Ichimoku Kinko Hyo Cloud",
        params: &[
            super::definition::ParamSpec::count("tenkan_p", 9, 1, 10000)
                .meaning("bars in the conversion line (Tenkan-sen) midpoint"),
            super::definition::ParamSpec::count("kijun_p", 26, 1, 10000)
                .meaning("bars in the base line (Kijun-sen) midpoint, also the cloud displacement"),
            super::definition::ParamSpec::count("senkou_b_p", 52, 1, 10000)
                .meaning("bars in the leading span B (Senkou Span B) midpoint"),
        ],
        checks: &[
            super::definition::Check::Less {
                lower: "tenkan_p",
                upper: "kijun_p",
            },
            super::definition::Check::Less {
                lower: "kijun_p",
                upper: "senkou_b_p",
            },
        ],
        facts: super::definition::IndicatorFacts::price().range_dependent(),
        verification: super::definition::Verification::Verified,
        build: |p| {
            Ok(Box::new(IchimokuEngine::new(
                p.count("tenkan_p"),
                p.count("kijun_p"),
                p.count("senkou_b_p"),
            )))
        },
    };
