use std::collections::HashMap;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::model::Bar;

use super::divergence::SlopeDivergence;
use super::exhaustion::Exhaustion;
use super::kernels::up_down_index;
use super::smoothing::{crossed_over, crossed_under, Ema, ExtremeWindow, Rma, SmootherKind};
use super::{Indicator, IndicatorAlert, IndicatorOutput};

/// How the average up/down moves feeding the RSI ratio are smoothed.
///
/// This is a property of the RSI core itself and independent of `avg_len` (which smooths the
/// finished RSI line) and `sig_len` (the signal line): those two keep their own smoothers in
/// either mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum RsiSmoothing {
    /// Wilder's own smoothing, `alpha = 1/N`, seeded with the SMA of the first `N` changes.
    /// The default, and the historical behaviour of this indicator.
    #[default]
    Wilder,
    /// Exponential smoothing, `alpha = 2/(N+1)`, seeded with the first actual change.
    ///
    /// A different formula, not a parametrisation of Wilder: `Ema(N)` reacts like
    /// `Wilder(2N - 1)`. Matching a period against another implementation therefore does not by
    /// itself produce matching values, and the seeds differ as well.
    Ema,
}

impl RsiSmoothing {
    /// The options of the `smoothing` parameter: Wilder's name for [`SmootherKind::Rma`], then the
    /// catalog name of [`SmootherKind::Ema`]. `wilder` is the accepted name of this one use of
    /// the Wilder average, kept as it is persisted by consumers.
    pub const NAMES: [&'static str; 2] = ["wilder", SmootherKind::Ema.name()];

    /// The kind of average this smoothing is: a documented subset of [`SmootherKind`].
    pub const fn kind(self) -> SmootherKind {
        match self {
            RsiSmoothing::Wilder => SmootherKind::Rma,
            RsiSmoothing::Ema => SmootherKind::Ema,
        }
    }

    /// The smoothing of this kind of average, `None` for a kind the RSI does not offer.
    pub const fn from_kind(kind: SmootherKind) -> Option<Self> {
        match kind {
            SmootherKind::Rma => Some(RsiSmoothing::Wilder),
            SmootherKind::Ema => Some(RsiSmoothing::Ema),
            _ => None,
        }
    }
}

impl From<RsiSmoothing> for SmootherKind {
    fn from(smoothing: RsiSmoothing) -> Self {
        smoothing.kind()
    }
}

/// Smooths the up/down moves for one RSI line, in whichever mode was selected.
///
/// Both modes report readiness the same way: `None` until `len` changes have been seen, so the
/// RSI line starts at the same bar regardless of the mode. In `Ema` mode the internal EMA is
/// already running before that — it is seeded with the first real change, never with an invented
/// starting value — but its early, seed-dominated values are not published.
#[derive(Debug, Clone)]
enum ChangeSmoother {
    Wilder(Rma),
    Ema { ema: Ema, len: usize, seen: usize },
}

impl ChangeSmoother {
    fn new(method: RsiSmoothing, len: usize) -> Self {
        match method {
            RsiSmoothing::Wilder => Self::Wilder(Rma::new(len)),
            RsiSmoothing::Ema => Self::Ema {
                ema: Ema::new(len),
                len,
                seen: 0,
            },
        }
    }

    fn update(&mut self, change: f64) -> Option<f64> {
        match self {
            Self::Wilder(rma) => rma.update(change),
            Self::Ema { ema, len, seen } => {
                let value = ema.update(change)?;
                *seen += 1;
                (*seen >= *len).then_some(value)
            }
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Wilder(rma) => rma.reset(),
            Self::Ema { ema, seen, .. } => {
                ema.reset();
                *seen = 0;
            }
        }
    }
}

/// Relative Strength Index with a smoothed line, a signal line and a slower context line.
///
/// The raw RSI averages the up and down moves of the close over `rsi_len` changes — Wilder's way
/// by default, exponentially under [`RsiSmoothing::Ema`] — and is `100 - 100 / (1 + up / down)`,
/// with `50` when nothing moved, `100` without down moves and `0` without up moves.
///
/// **`value` is not that raw RSI.** It is the line: an `Ema(avg_len)` over the raw RSI with the
/// first-sample seed of the shared [`Ema`], clamped to `0..=100`. With the registry default
/// `avg_len = 3` the published RSI lags and deviates from the raw figure; `avg_len = 1` gives the
/// raw RSI itself.
///
/// `extra["raw"]`: the unsmoothed RSI before the `avg_len` smoothing (equals `value` for
/// `avg_len = 1`). `extra["signal"]`: `Ema(sig_len)` over the line. `extra["ctx"]`: the same construction over
/// `ctx_len` changes (default 100), present once that many changes exist; the trend wedge is judged
/// between line and context (`SlopeDivergence`). Alerts fire on line/signal crosses (inside the extreme zones when
/// `require_extreme_zone` is set), on crosses of `mid_line`, on the trend wedge (`bull_/bear_trend_wedge`) and on exhaustion of
/// the line (`Exhaustion` with its defaults — it needs its own 200 bars of line history on top
/// of the warmup before it can fire).
///
/// First output: once `rsi_len` changes exist, i.e. with the `rsi_len + 1`-th bar.
/// [`Indicator::reset`] clears all averages.
#[derive(Debug, Clone)]
pub struct Rsi {
    mid_line: f64,
    oversold: f64,
    overbought: f64,
    require_extreme_zone: bool,
    rsi_len: usize,
    ctx_len: usize,
    avg_len: usize,
    sig_len: usize,
    smoothing: RsiSmoothing,

    prev_close: Option<f64>,
    avg_gain: ChangeSmoother,
    avg_loss: ChangeSmoother,
    rsi_avg: Ema,
    signal_avg: Ema,
    extreme_window: ExtremeWindow,
    prev_rsi_line: Option<f64>,
    prev_signal: Option<f64>,
    bars_seen: usize,
    warmup_period: usize,

    ctx_avg_gain: ChangeSmoother,
    ctx_avg_loss: ChangeSmoother,
    ctx_avg: Ema,
    divergence: SlopeDivergence,
    exhaustion: Exhaustion,

    alerts: RsiAlerts,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RsiAlerts {
    pub bull_extreme: bool,
    pub bear_extreme: bool,
    pub bull_mid_cross: bool,
    pub bear_mid_cross: bool,
    pub bull_divergence: bool,
    pub bear_divergence: bool,
    pub bull_exhaustion: bool,
    pub bear_exhaustion: bool,
    pub extreme_strength: f64,
    pub divergence_strength: f64,
    pub exhaustion_strength: f64,
}

impl Rsi {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rsi_len: usize,
        avg_len: usize,
        sig_len: usize,
        mid_line: f64,
        overbought: f64,
        oversold: f64,
        lookback_extreme: usize,
        require_extreme_zone: bool,
        ctx_len: usize,
        div_len: usize,
        div_min: f64,
    ) -> Self {
        Self {
            mid_line,
            oversold,
            overbought,
            require_extreme_zone,
            rsi_len,
            ctx_len,
            avg_len,
            sig_len,
            smoothing: RsiSmoothing::Wilder,
            prev_close: None,
            avg_gain: ChangeSmoother::new(RsiSmoothing::Wilder, rsi_len),
            avg_loss: ChangeSmoother::new(RsiSmoothing::Wilder, rsi_len),
            rsi_avg: Ema::new(avg_len),
            signal_avg: Ema::new(sig_len),
            extreme_window: ExtremeWindow::new(lookback_extreme),
            prev_rsi_line: None,
            prev_signal: None,
            bars_seen: 0,
            warmup_period: rsi_len + 1,
            ctx_avg_gain: ChangeSmoother::new(RsiSmoothing::Wilder, ctx_len),
            ctx_avg_loss: ChangeSmoother::new(RsiSmoothing::Wilder, ctx_len),
            ctx_avg: Ema::new(avg_len),
            divergence: SlopeDivergence::new(div_len, div_min),
            exhaustion: Exhaustion::with_defaults(),
            alerts: RsiAlerts::default(),
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(14, 3, 3, 50.0, 70.0, 30.0, 5, true, 100, 4, 10.0)
    }

    pub fn with_period(rsi_len: usize) -> Self {
        Self::new(rsi_len, 3, 3, 50.0, 70.0, 30.0, 5, true, 100, 4, 10.0)
    }

    /// Selects how the up/down moves are smoothed; see [`RsiSmoothing`].
    ///
    /// Additive to the existing constructors, which keep the Wilder default. The choice applies
    /// to the main line *and* the context line — each with its own period (`rsi_len`/`ctx_len`) —
    /// so the divergence comparison is never between two differently smoothed series.
    ///
    /// Resets the smoothing state, so this belongs before the first bar, not mid-series.
    pub fn with_smoothing(mut self, method: RsiSmoothing) -> Self {
        self.smoothing = method;
        self.avg_gain = ChangeSmoother::new(method, self.rsi_len);
        self.avg_loss = ChangeSmoother::new(method, self.rsi_len);
        self.ctx_avg_gain = ChangeSmoother::new(method, self.ctx_len);
        self.ctx_avg_loss = ChangeSmoother::new(method, self.ctx_len);
        self
    }

    pub fn smoothing(&self) -> RsiSmoothing {
        self.smoothing
    }
}

impl Indicator for Rsi {
    fn name(&self) -> &str {
        "rsi"
    }

    fn warmup_period(&self) -> usize {
        self.warmup_period
    }

    fn convergence_period(&self) -> usize {
        let core = match self.smoothing {
            RsiSmoothing::Wilder => self.rsi_len as f64,
            RsiSmoothing::Ema => super::ema_tau(self.rsi_len),
        };
        // The context line (`ctx_len`) is excluded, see `Indicator::convergence_period`.
        (self.warmup_period).max(super::settle_bars(&[
            core,
            super::ema_tau(self.avg_len),
            super::ema_tau(self.sig_len),
        ]))
    }

    fn on_bar(&mut self, bar: &Bar) -> Option<IndicatorOutput> {
        self.alerts = RsiAlerts::default();
        self.bars_seen += 1;

        let close = bar.close;
        let prev_close = match self.prev_close {
            None => {
                self.prev_close = Some(close);
                return None;
            }
            Some(p) => p,
        };
        self.prev_close = Some(close);

        let change = close - prev_close;
        let gain = change.max(0.0);
        let loss = (-change).max(0.0);

        let ctx_line = match (
            self.ctx_avg_gain.update(gain),
            self.ctx_avg_loss.update(loss),
        ) {
            (Some(ctx_avg_gain), Some(ctx_avg_loss)) => {
                let ctx_raw = up_down_index(ctx_avg_gain, ctx_avg_loss, 50.0);
                self.ctx_avg.update(ctx_raw)
            }
            _ => None,
        };

        let (avg_gain, avg_loss) = match (self.avg_gain.update(gain), self.avg_loss.update(loss)) {
            (Some(g), Some(l)) => (g, l),
            _ => return None,
        };

        let raw_rsi = up_down_index(avg_gain, avg_loss, 50.0).clamp(0.0, 100.0);

        let rsi_line = self.rsi_avg.update(raw_rsi)?.clamp(0.0, 100.0);
        let signal = self.signal_avg.update(rsi_line)?.clamp(0.0, 100.0);

        let extreme = self.extreme_window.push(rsi_line);
        let was_oversold = extreme
            .map(|(low, _)| low <= self.oversold)
            .unwrap_or(false);
        let was_overbought = extreme
            .map(|(_, high)| high >= self.overbought)
            .unwrap_or(false);

        if let (Some(prev_rsi), Some(prev_sig)) = (self.prev_rsi_line, self.prev_signal) {
            let bull_cross = crossed_over(prev_rsi, prev_sig, rsi_line, signal);
            let bear_cross = crossed_under(prev_rsi, prev_sig, rsi_line, signal);
            self.alerts.bull_extreme = bull_cross && (!self.require_extreme_zone || was_oversold);
            self.alerts.bear_extreme = bear_cross && (!self.require_extreme_zone || was_overbought);
            self.alerts.bull_mid_cross =
                crossed_over(prev_rsi, self.mid_line, rsi_line, self.mid_line);
            self.alerts.bear_mid_cross =
                crossed_under(prev_rsi, self.mid_line, rsi_line, self.mid_line);

            self.alerts.extreme_strength = if self.alerts.bull_extreme {
                extreme
                    .map(|(low, _)| {
                        super::threshold_strength(self.oversold - low, self.oversold.abs())
                    })
                    .unwrap_or(0.0)
            } else if self.alerts.bear_extreme {
                extreme
                    .map(|(_, high)| {
                        super::threshold_strength(high - self.overbought, self.overbought.abs())
                    })
                    .unwrap_or(0.0)
            } else {
                0.0
            };
        }
        self.prev_rsi_line = Some(rsi_line);
        self.prev_signal = Some(signal);

        let exhaustion = self.exhaustion.update(rsi_line, bar.high, bar.low);
        self.alerts.bull_exhaustion = exhaustion.bull;
        self.alerts.bear_exhaustion = exhaustion.bear;
        self.alerts.exhaustion_strength = exhaustion.strength;

        let mut extra = HashMap::new();
        extra.insert("raw".to_string(), raw_rsi);
        extra.insert("signal".to_string(), signal);
        if let Some(ctx_line) = ctx_line {
            let div = self.divergence.update(rsi_line, ctx_line);
            self.alerts.bull_divergence = div.bull;
            self.alerts.bear_divergence = div.bear;
            self.alerts.divergence_strength = if div.bull || div.bear {
                ((div.fast_dir.abs() - self.divergence.div_min()) / self.divergence.div_min())
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            extra.insert("ctx".to_string(), ctx_line);
        }

        Some(IndicatorOutput::with_extra(rsi_line, extra))
    }

    fn reset(&mut self) {
        self.prev_close = None;
        self.avg_gain.reset();
        self.avg_loss.reset();
        self.rsi_avg.reset();
        self.signal_avg.reset();
        self.extreme_window.reset();
        self.prev_rsi_line = None;
        self.prev_signal = None;
        self.bars_seen = 0;
        self.ctx_avg_gain.reset();
        self.ctx_avg_loss.reset();
        self.ctx_avg.reset();
        self.divergence.reset();
        self.exhaustion.reset();
        self.alerts = RsiAlerts::default();
    }

    fn alerts(&self) -> Vec<IndicatorAlert> {
        let a = self.alerts;
        let mut out = Vec::new();
        if a.bull_extreme {
            out.push(IndicatorAlert {
                kind: "bull_extreme".to_string(),
                note: "RSI · BULL CROSS OVERSOLD".to_string(),
                strength: a.extreme_strength,
            });
        }
        if a.bear_extreme {
            out.push(IndicatorAlert {
                kind: "bear_extreme".to_string(),
                note: "RSI · BEAR CROSS OVERBOUGHT".to_string(),
                strength: a.extreme_strength,
            });
        }
        if a.bull_mid_cross {
            out.push(IndicatorAlert {
                kind: "bull_mid_cross".to_string(),
                note: "RSI · CROSS ABOVE 50".to_string(),
                strength: 1.0,
            });
        }
        if a.bear_mid_cross {
            out.push(IndicatorAlert {
                kind: "bear_mid_cross".to_string(),
                note: "RSI · CROSS BELOW 50".to_string(),
                strength: 1.0,
            });
        }
        if a.bull_divergence {
            out.push(IndicatorAlert {
                kind: "bull_trend_wedge".to_string(),
                note: "RSI · BULL TREND WEDGE".to_string(),
                strength: a.divergence_strength,
            });
        }
        if a.bear_divergence {
            out.push(IndicatorAlert {
                kind: "bear_trend_wedge".to_string(),
                note: "RSI · BEAR TREND WEDGE".to_string(),
                strength: a.divergence_strength,
            });
        }
        if a.bull_exhaustion {
            out.push(IndicatorAlert {
                kind: "bull_exhaustion".to_string(),
                note: "RSI · BULL EXHAUSTION".to_string(),
                strength: a.exhaustion_strength,
            });
        }
        if a.bear_exhaustion {
            out.push(IndicatorAlert {
                kind: "bear_exhaustion".to_string(),
                note: "RSI · BEAR EXHAUSTION".to_string(),
                strength: a.exhaustion_strength,
            });
        }
        out
    }
}

/// Registry definition of `rsi` (plan 49). `smoothing` exists only in the typed map.
pub const RSI_DEFINITION: super::definition::IndicatorDefinition = super::definition::IndicatorDefinition {
    name: "rsi",
    aliases: &[],
    description: "Relative Strength Index (build_typed accepts smoothing=wilder|ema for the up/down averages; wilder is the default)",
    params: &[
        super::definition::ParamSpec::choice("smoothing", "wilder", &RsiSmoothing::NAMES, false)
            .meaning("how the up and down moves are averaged"),
        super::definition::ParamSpec::count("rsi_len", 14, 1, 10000).meaning("changes in the RSI average"),
        super::definition::ParamSpec::count("avg_len", 3, 1, 10000).meaning("EMA over the raw RSI (the line)"),
        super::definition::ParamSpec::count("sig_len", 3, 1, 10000).meaning("EMA over the line (signal)"),
            super::definition::ParamSpec::number("overbought", 70.0, 0.0, 100.0)
                .threshold()
                .meaning("upper zone, alerts above it"),
            super::definition::ParamSpec::number("oversold", 30.0, 0.0, 100.0)
                .threshold()
                .meaning("lower zone, alerts below it"),
    ],
        checks: &[super::definition::Check::Less {
            lower: "oversold",
            upper: "overbought",
        }],
    facts: super::definition::IndicatorFacts::ratio().bounded(0.0, 100.0).extras(&[
            super::definition::OutputField::always("raw", super::unit::IndicatorUnit::Ratio, "unsmoothed RSI before the avg_len smoothing"),
            super::definition::OutputField::always("signal", super::unit::IndicatorUnit::Ratio, "EMA of the RSI line"),
            super::definition::OutputField::sometimes("ctx", super::unit::IndicatorUnit::Ratio, "the same line over ctx_len changes, present once that many changes exist"),
        ]),
    verification: super::definition::Verification::Verified,
    build: |p| {
        let smoothing = match p.choice("smoothing") {
            "wilder" => RsiSmoothing::Wilder,
            name => SmootherKind::from_name(name)
                .and_then(RsiSmoothing::from_kind)
                .unwrap_or_default(),
        };
        Ok(Box::new(
            Rsi::new(
                p.count("rsi_len"),
                p.count("avg_len"),
                p.count("sig_len"),
                50.0,
                p.number("overbought"),
                p.number("oversold"),
                5,
                true,
                100,
                4,
                10.0,
            )
            .with_smoothing(smoothing),
        ))
    },
};
