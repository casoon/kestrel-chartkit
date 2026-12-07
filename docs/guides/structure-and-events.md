---
title: Structure and events
description: Structure detectors report what they find in two ways, as typed artifacts and zones with a known time, and as alerts on the bar the event becomes known. Four event detectors build on confirmed pivots.
order: 6
---

## Pivots: event time and knowledge time

A pivot is only known some bars after it formed. `structure::confirmed_pivots(bars, pivot_len)`
returns every confirmed pivot over a series, oldest first, as `ConfirmedPivot`:

| Field          | Content                                                                 |
| -------------- | ----------------------------------------------------------------------- |
| `id`           | The pivot bar's timestamp. Stable across recalculations                 |
| `timestamp`    | Event time: the pivot bar (equal to `id`)                               |
| `confirmed_at` | Knowledge time: the bar `pivot_len` bars later that confirmed the pivot |
| `price`        | The bar's high or low                                                   |
| `is_high`      | `true` for a pivot high                                                 |

Until `confirmed_at`, the pivot does not exist, so nothing repaints. The test is non-strict: the
pivot's high must be at least as high as every bar `pivot_len` bars to either side (lows
mirrored). A bar can be a pivot high and a pivot low at once; the pair `(id, is_high)` stays
unique.

## ZigZag nodes

`zigzag` and `zigzag_advanced` turn pivots into swing nodes. A pivot of the kind of the newest
node moves that node if it is more extreme. A pivot of the other kind adds a node once it lies
beyond the newest node on its own side by the deviation: a pivot high above the low, a pivot low
below the high. The move is signed, so a pivot high that forms below the running low, as after a
gap down behind which the lows keep falling, adds nothing; the low stays until a lower pivot low
replaces it. On a bar that is both a pivot high and a pivot low, the pivot of the newest node's
kind is applied first, and before the first node such a bar starts none.

`ZigZagEngine::nodes()` and `AdvancedZigZagEngine::nodes()` therefore are a pivot sequence after
every bar: highs and lows alternate, timestamps do not decrease, every high lies above and every
low below the node before it. That is the input the Elliott validators, `ChartPatternDetector`
and `HarmonicDetector` expect. `AdvancedZigZagEngine::reduce` and `project_to_timeframe` return
pivot sequences as well; the projection keeps the most extreme high and low node per bucket and
then drops what no longer alternates or lies on the wrong side of its predecessor. A series and
its mirror image (every price negated, highs and lows exchanged) give mirrored nodes.

In `zigzag_advanced` every node but the newest is confirmed and no longer moves; the newest is
the running node (`current_leg()`).

## Trendlines

`trendlines` draws a support line through the confirmed ZigZag lows and a resistance line through
the confirmed highs, bar by bar. Its first five parameters are those of `zigzag_advanced` and name
the same nodes; `tolerance_atr` (default 0.25, this crate's convention) times the ATR of the bar is
the one tolerance of the calculation. For the support line, the resistance line mirrored:

```text
segment = the confirmed nodes since the last break of this line, beginning with a low

on the bar that confirms a low c, with a low before it in the segment:
    a = the oldest low for which no low between a and c lies more than the tolerance
        below the line through a and c; older nodes leave the segment
    line(time)   = a.price + (c.price - a.price) / (c.time - a.time) · (time - a.time)
    node_touches = the lows from a to c within the tolerance of the line
    channel      = line + the largest distance of a high after a above the line

on every bar that confirms a node, while a line exists:
    channel_node_touches = the highs after a within the tolerance of the channel parallel

on every bar from the one that fixed the line:
    touch:          |low - line| <= tolerance
    channel_touch:  |high - channel| <= tolerance
    break:          close < line        -> the line ends, the segment is emptied
```

A node or a low exactly `tolerance` from the line touches it and does not pierce it, and a close
on the line is no break; see [A price on a mark](#a-price-on-a-mark).

A node only counts once it is confirmed, so a line is known later than its newest anchor lies:
nothing repaints. Every newly confirmed low is the newest anchor and fixes the line anew. The line
is straight in time, like `TrendLine`.

`value` counts the lines in the output. `extra` carries `atr` and `tolerance`, and per line
(`support_`, `resistance_`) what a chart draws: `value` (the line at this bar), `start_price` /
`start_bars_back` and `end_price` / `end_bars_back` (the anchors), `nodes`, `node_touches`,
`touches` (bars within the tolerance since the line was fixed), the flags `touch`, `formed` and
`break` for this bar, and `channel_value` / `channel_width` while a node of the other kind lies
beyond the line. A broken line is in the output of its break bar, with the line value the close
crossed, and gone from the next. Alerts: `bear_support_line_break`, `bull_resistance_line_break`.
`TrendlineEngine::support()` and `resistance()` return the same lines as `Trendline`.

The nodes behind the counts are in the output too, so a chart can mark them. The touching nodes
of a line are `node_touch_<i>_bars_back` and `node_touch_<i>_price`, numbered from 1, oldest
first; with up to 8 touching nodes the first is the anchor `a` and the last is always the anchor
`c`. While the line has a channel, `channel_node_touches` counts the nodes of the other kind after
`a` that lie within the tolerance of the parallel (the node that gives the width is one of them),
`channel_node_touch_<i>_bars_back` / `_price` name them, and `channel_touch` is 1 on a bar whose
high (below a resistance line: whose low) comes within the tolerance of the parallel. Each list
names at most 8 nodes (`TRENDLINE_LISTED_NODES`), the newest ones, while the counts cover all;
`Trendline::touching_nodes` and `channel_touching_nodes` hold every node. A line with
`node_touches >= 2` and `channel_node_touches >= 2` has two touches on each boundary. The lists
are fixed with the tolerance of the bar that computed them: the bar that fixed the line, and for
the parallel the bar of the latest confirmed node.

`ChartPatternDetector::scan` fits the same two-point lines over a finished node list and returns
the line through the highs and the line through the lows side by side. It gives no line where a
node in between pierces it by more than `tolerance_pct`; `trendlines` moves the anchor forward
instead.

## Zones

`find_sr_zones(bars, pivot_len)` uses the same pivot test and returns up to two supports below and
two resistances above the last close, nearest first, as `SupportResistanceZone`. Each zone carries
`pivot_ts`, the event time of the pivot it came from. When close pivots merge into one level, the
earliest timestamp is kept: the zone formed when the area first turned. `pivot_ts` is `0` when no
pivot time is known.

The band width is set by `ZoneTolerance { half_width, dedup_distance }`, both in price points.
`find_sr_zones` uses `ZoneTolerance::relative_to_price` (0.25 % half width, 0.5 % merge distance);
`find_sr_zones_with_tolerance` takes your own, typically derived from ATR. A zero or non-finite
value falls back to the price-relative one.

`ZoneRegistry` tracks zones over time. `register_with_source` records which detector produced a
zone, `update(bar, atr)` moves it through `ZoneState` (`Active`, `Touched`, `Reacted`, `Broken`,
`Flipped`), and a close more than 0.2 ATR beyond the outer edge breaks it.

Two detectors hold their own zones and expose them directly:

- `OrderBlockEngine::active_zones()` returns every active `OrderBlockZone`
  (`is_bullish`, `top`, `bottom`, `created_bar`, `mitigated`).
- `LiquidityFvgEngine::zones()` returns the open `FvgZone`s (`is_bullish`, `top`, `bottom`,
  `created_bar`), oldest first. A bullish gap is dropped once a later low reaches its bottom, a
  bearish one once a later high reaches its top. At most 20 are held.

`created_bar` counts bars since the engine started, not a timestamp.

## Levels and zones in the output

Two detectors list what they track in `extra`, so a chart can draw it without recomputing
anything. Lists are numbered from 1, oldest first; an entry keeps its place until it is dropped,
after which the later ones move up.

**`kestrel_equal_level_liquidity`** groups confirmed pivots into levels: a pivot high joins the first
buy-side level within `eq_tolerance_atr · ATR` of it (the level's price becomes the mean of its
pivots) or founds a new one; pivot lows form the sell-side levels. `extra["atr"]` is the ATR of
the bar and `extra["tolerance"]` the absolute tolerance, the half-width of every level's band.
`bsl_levels` and `ssl_levels` count the levels with at least `list_min_touches` pivots (default
2, the levels that take part in ranking and events; 1 lists single pivots too), and level `i` has
`bsl_<i>_price`, `_touches` (its pivots), `_tests`, `_status` (0 unswept, 1 swept, 2 broken out,
3 reclaimed), `_first_bars_back` and `_last_bars_back` (its first and latest pivot),
`_swept_bars_back` once swept, and `_event`, the bit mask of what happened to it on this bar:
1 a pivot joined or founded it, 2 test, 4 sweep, 8 breakout, 16 stop hunt, 32 reclaim.

```text
tolerance = eq_tolerance_atr · ATR
test:     high >= price - tolerance  and  low <= price + tolerance,
          and the previous bar's range did not reach the band      (from the bar after the level was created)
sweep:    high >= price + min_sweep_atr · ATR, for the first time   (levels with at least min_touches pivots)
          close below that mark -> swept, close at or above it -> broken out
reclaim:  within reclaim_bars bars of the sweep, close <= price - min_close_back_atr · ATR with high >= price
```

A swept level leaves the ranking (`primary_bsl`, `secondary_bsl`) but stays in the list with its
status. Sell-side levels mirror every line.

**`kestrel_structure_zones`** lists every tracked zone, the broken ones included, until it expires after
200 bars: `value` is their number, `extra["atr"]` the ATR, and zone `i` has `zone_<i>_lower`,
`_upper`, `_type`, `_role` (1 support, -1 resistance), `_status` (0 fresh, 1 tested, 2 confirmed,
3 broken, 4 flipped), `_tests`, `_age` and `_event` (1 created, 2 test, 4 bounce, 8 break, 16 role
reversal). Once a zone has broken, `_break_bars_back` and `_break_close` name the bar and the
close of its latest break; once it has flipped, `_flip_bars_back` names that bar. For a
resistance zone, support mirrored:

```text
visit:          high >= lower  and  low <= upper
test:           a visit when the previous bar was none                   -> tests + 1
break:          close > upper  and  previous close <= upper              -> status broken
role reversal:  a broken zone, a later visit with close > midpoint       -> status flipped, role support
```

The assessment keys (`support_*`, `resistance_*`) keep describing the nearest unbroken zone on
either side of the close.

### A price on a mark

Levels, zones and trendlines compare a price with a mark that is computed: the mean of a level's
pivots, a level plus a multiple of the ATR, the value of a line between two nodes. In binary
floating point such a mark, and a difference of two prices, is off its decimal value by a few
units in the last place: `100.2 - 100.0` is `0.20000000000000284`. Compared as computed, a
distance of exactly the tolerance would be inside for one pair of prices and outside for another.

The convention (`indicator::MARK_TOLERANCE = 1e-9`): a price within `1e-9 · ATR` of a mark is on
the mark, and a distance within `1e-9 · ATR` of a tolerance is on the tolerance. "At most", "at
least" and "within" are met by a price on the mark; "above", "below" and "less than" are not.

| | on the mark means |
|---|---|
| `kestrel_equal_level_liquidity` | a pivot exactly `tolerance` from a level joins it; a high on the lower edge of the band is a test; a high on the sweep mark sweeps and a close on it breaks out; a close on the close-back mark with the high on the level reclaims; a level exactly `max_distance_atr` away is kept and one exactly `alert_distance_atr` away is near; a level on the close is on neither side of it |
| `trendlines` | a node exactly `tolerance` beyond the line does not pierce it and touches it; a low exactly `tolerance` from it is a touch; a close on the line is no break; a node of the other kind on the line gives no channel |
| `kestrel_structure_zones` | a high on the lower edge visits the zone; a close on the far edge is no break; a close on the midpoint is on neither side; swing highs exactly 0.1 ATR apart are not equal highs, which need less |

With pivot highs at 100.00 and 100.20, an ATR of 2 and `eq_tolerance_atr = 0.10`, the tolerance is
0.20 and the two pivots form one level at 100.10. The margin is in ATR like every bound it
guards, so a series and its mirror image decide alike; it holds while the ATR is more than about a
millionth of the price. Comparisons of two prices of the series with each other, and in
`kestrel_equal_level_liquidity` and `kestrel_structure_zones` the ratios of the candle and of
volume and the distance classes of the assessment, are taken as computed.

## Artifacts

`IndicatorOutput::artifacts` holds typed results as the `Artifact` enum: `Pivot`, `Zone`,
`Profile` and `Scenario`. `ZoneArtifact` and `ProfileArtifact` carry `from_ts`/`to_ts`, the first
and last bar they were derived from. `None` means unknown, not "now"; `span()` returns both bounds
only when both are set. The volume profile detectors emit `hvn_zone`, `lvn_zone` and
`absorption_zone` zones this way. `TaggedArtifact` pairs an artifact with the `SeriesIdentity` it
was computed on.

## Alerts

`Indicator::alerts()` lists the events of the last bar as `IndicatorAlert { kind, note, strength }`.
`kind` is the machine-readable name to match on, `note` a display label, `strength` a value
between 0 and 1. The detectors below prefix directional kinds with `bull_` or `bear_`.

Alert kinds are part of the API. Recent breaking changes:

- `volatility_regime` reports `volatility_squeeze` and `volatility_expansion` (0.16).
- `rsi` and `cci` add `bull_exhaustion` and `bear_exhaustion` (0.17).
- `wavetrend` reports `bull_cross`/`bear_cross` and `bull_extreme`/`bear_extreme` (0.22).

Crosses use `crossed_over`/`crossed_under` with a relative tolerance (`CROSS_TOLERANCE_REL`,
`1e-9`), so a line sitting a rounding error away from its signal line does not fire.

`AlertEvent` wraps an alert once its context is known: timestamp, `EventPhase` (`Setup`, `Watch`,
`Trigger`, `Invalidation`, `Expiry`, `TargetHit`), instrument and timeframe. Its `event_id` is
derived from all of them, so `AlertDeduplicator::admit` drops a replayed bar but keeps the same
event on another instrument or timeframe.

When one consumer runs several instances of the same indicator (RSI 14 and RSI 21 on one
instrument and timeframe), their alerts share kind, phase and timestamp. Label each instance with
`AlertEvent::with_source("rsi_14")`: the label joins the identity, so the instances stay apart,
while an event without a source keeps exactly the ID it had before.

```rust
use kestrel_chartkit::{build_checked, AlertDeduplicator, AlertEvent, Bar, EventPhase};
use std::collections::HashMap;

fn events(bars: &[Bar]) -> Result<(), Box<dyn std::error::Error>> {
    let mut detector = build_checked("zone_rejection", &HashMap::new())?;
    let mut seen = AlertDeduplicator::new();
    for bar in bars {
        let Some(out) = detector.on_bar(bar) else { continue };
        for alert in detector.alerts() {
            let event = AlertEvent::new(alert, bar.timestamp, EventPhase::Trigger)
                .with_instrument("EXAMPLE");
            if seen.admit(&event) {
                println!("{} stop {:?}", event.alert.kind, out.extra.get("wick"));
            }
        }
    }
    Ok(())
}
```

## Warmup and settling

`warmup_period()` is the 1-based bar of the first value — SMA(20) answers 20. Where the first
value depends on the data (`kestrel_leg_character` waits for a completed leg, `kestrel_structure_zones` for the
volume average when there is volume), it is the earliest possible bar. Size a history window by the
settle measures below, not by the warmup: recursive state keeps the imprint of the series start
much longer. `indicator::settle::settle_bars(name, &params, bar_seconds)` measures
after how many bars all outputs no longer depend on where the series began;
`alert_settle_bars` asks the same for alert kinds only, the measure for warming up a backtest or a
live process. Both return `None` for indicators that never converge, such as cumulative ones.

## Event detectors

All four are causal: an event is reported on the bar on which it becomes known, never earlier.
The natural invalidation level of an event is in `extra["wick"]` for the first three and in
`extra["pivot_price"]` for the divergences, present only on event bars.

### zone_rejection

A failed breakout at a confirmed zone. Zones are built from strict pivots: a pivot joins an intact
zone of its kind if it lies within `tolerance_atr` ATR of its band and the zone stays narrower
than `max_width_atr` ATR; otherwise it opens a new one. A zone is confirmed after `min_touches`
pivots and dropped on a close more than 0.2 ATR beyond its outer edge.

| Parameter       | Default |
| --------------- | ------- |
| `pivot_len`     | 5       |
| `atr_len`       | 14      |
| `tolerance_atr` | 0.25    |
| `max_width_atr` | 2       |
| `min_touches`   | 2       |

`bull_failed_breakout`: the low pierces a confirmed support's bottom, the close is back above it.
`bear_failed_breakout` mirrors it at resistance. An outside bar doing both reports neither.
`value` is `1`, `-1` or `0`; `extra["wick"]` is the event bar's low (high); `extra["zones"]`
counts the confirmed zones. Strength grows with the zone's touches.

### double_pattern

Double bottom and double top while they form. A new pivot low is paired with an earlier one that
lies within `tolerance_atr` ATR, at least `2 · pivot_len` and at most `max_gap` bars back, with a
counter-swing of at least `min_depth_atr` ATR in between and no close below the lower low. The
highest high of the counter-swing is the neckline.

| Parameter       | Default |
| --------------- | ------- |
| `pivot_len`     | 5       |
| `atr_len`       | 14      |
| `tolerance_atr` | 0.5     |
| `min_depth_atr` | 1.5     |
| `max_gap`       | 100     |
| `max_wait`      | 50      |

`bull_double_bottom_forming` fires when the second pivot is confirmed (`value` `1`),
`bull_double_bottom` on the first close above the neckline within `max_wait` bars (`value` `2`);
`bear_double_top_forming` and `bear_double_top` mirror them with `-1`/`-2`. A close beyond the
pattern's extreme or the end of `max_wait` ends it without an alert. Event bars carry `neckline`,
`target` (neckline plus pattern height) and `wick` (the lower low, or higher high).

### chart_patterns and harmonic_patterns

`ChartPatternDetector` and `HarmonicDetector` as per-bar events. Each entry runs its own ZigZag
(the parameters and defaults of `zigzag_advanced`) and hands the detector the newest confirmed
nodes every time one is confirmed; the running leg is never an input. An instance (a pattern kind
and its anchor nodes) is found on the bar that confirms its last anchor, and the detector's own
lifecycle rule then follows it: one alert on the bar the rule reports it confirmed, nothing for an
instance the rule invalidates. The bars between the last anchor and the bar that confirms it are
replayed through the rule, so a neckline break inside that swing is dated to the confirming bar.
Overlapping instances are each followed and each raises its own alert; the ranking of the batch scan
does not take part. An instance still open when `pending_swings` (default 2) further nodes have been
confirmed behind its last anchor expires without an alert.

| Parameter                                         | Default | `chart_patterns` | `harmonic_patterns` |
| ------------------------------------------------- | ------- | :--------------: | :-----------------: |
| `depth`, `backstep`, `deviation_mode`, `deviation_pct`, `atr_len` | 3, 2, percent, 1, 14 | yes | yes |
| `tolerance_pct`                                   | 2       | yes              |                     |
| `flat_pct`                                        | 1.5     | yes              |                     |
| `ratio_tolerance`                                 | 0.03    |                  | yes                 |
| `min_prz_share`                                   | 0.005   |                  | yes                 |
| `pending_swings`                                  | 2       | yes              | yes                 |

`value` is the direction of the latest confirmed instance (`1`, `-1`, `0` before the first).
Alerts are `bull_<kind>` / `bear_<kind>`: for the triangles, wedges and the broadening formation
the side of the breakout, for the 1-2-3 and the Wolfe wave the swing structure, for the reversal
family the pattern (top: bearish), for the flag the direction of its pole, for cup and handle
bullish and for its inverse bearish, for harmonics the resolution at D. `extra["pattern"]` is the kind
code: for `chart_patterns` 1 triangle, 2 ascending triangle, 3 descending triangle, 4 broadening,
5 rising wedge, 6 falling wedge, 7 one-two-three, 8 Wolfe wave, 9 double top, 10 double bottom,
11 triple top, 12 triple bottom, 13 head and shoulders, 14 inverse head and shoulders, 15 flag,
16 cup and handle, 17 inverse cup and handle; for
`harmonic_patterns` the row of the ratio table (1 gartley, 2 bat, 3 butterfly, 4 crab, 5 deep crab,
6 shark). On a confirming bar `extra` also has `level` (the line or neckline the close went
through), `invalidation` (the pattern's extreme, the 1-2-3's second node, the flag's opposite
channel line, the handle's extreme, the far edge of the PRZ),
`fit` (chart patterns), `target` (Wolfe wave: the line through points 1 and 4) and, for harmonics,
`prz_low`, `prz_high` and `d`; with several instances on one bar these describe the first.
`extra["active"]` counts the instances followed, `extra["confirmed"]` those confirmed on the bar.
The auto-fitted trendlines of the batch detector are the `trendlines` entry's. The Wolfe wave of
`ChartPatternDetector` follows Bill Wolfe's rules: five alternating nodes where, for points 1, 3, 5 as lows (`bull_wolfe_wave`), point 3 is below point 1, point 4 is above point 1 and below point 2, line 1-3 and line 2-4 converge, and point 5 undercuts the 1-3 line projected to its time; for highs the mirror image (`bear_wolfe_wave`). `fit` is the convergence, `1 - gap(5) / gap(1)`; `tolerance_pct` plays no part.

The flag is five alternating nodes: the first two are the pole, the other four a channel. For a
bullish flag (a rising pole; mirrored for `bear_flag`) the channel makes lower highs and lower lows,
its two lines (through the highs, through the lows) change their distance across the window by at
most 25 % (`FLAG_PARALLEL`; a channel narrowing faster is a pennant, which is not reported), and its
lowest node gives back at most half the pole (`FLAG_MAX_RETRACE`). How fast the pole rose is not
tested. `fit` is the parallelism; the close beyond the channel line on the pole's side confirms, the
close beyond the other line invalidates. Cup and handle is four alternating nodes: a high (left
rim), a low (bottom), a high (right rim) and a low (handle). The rims match within `tolerance_pct`,
the bottom lies more than that below the left rim, the handle low stays at or above the midpoint
between the right rim and the bottom and comes at most half the rim-to-rim time after the right
rim. The close above the right rim confirms, the close below the handle low invalidates; the
inverse (`bear_inverse_cup_and_handle`) is the mirror image. The rounding of the cup is not tested:
on swing nodes a rounded bottom and a V are the same three points. For the same reason the head and
right shoulder of an inverse head and shoulders whose right shoulder stays in the upper half are a
cup and handle as well, and both alerts are raised.

### kestrel_bottom_formation

A bottom as a sequence of four stages, a top as the same sequence on mirrored prices:

1. **Attempt:** a new low below the last swing low of a falling sequence, reclaimed on the same bar.
2. **Stabilized:** a confirmed higher low above the attempt low.
3. **Structure shift:** a close above the intermediate high between attempt and higher low.
4. **Confirmed:** a retest within `retest_atr` ATR of that high holds, then a close above the
   highest high since the shift.

| Parameter        | Default |
| ---------------- | ------- |
| `pivot_len`      | 5       |
| `max_stage_bars` | 30      |
| `retest_atr`     | 0.5     |

A close below the attempt low fails the run, and after the shift so does a close below the
stabilizing low. A stage that waits longer than `max_stage_bars` expires. Only one run per side is
open at a time. Alerts: `bull_bottom_attempt`, `bull_bottom_stabilized`, `bull_structure_shift`,
`bull_bottom_confirmed` and the `bear_top_*`/`bear_structure_shift` counterparts. `value` is the
stage reached on this bar (`1` to `4`, negative for a top); `extra["bottom_stage"]` and
`extra["top_stage"]` carry the open stage on every bar, `extra["wick"]` the attempt extreme.
`indicator::bottom_formation::runs(bars, side)` returns every run over a series as `Run`, with the
bar index of each stage.

### pivot_divergence and oscillator_pivot_divergence

Both compare pivots of price with an oscillator selected by `oscillator`: `0` RSI, `1` WaveTrend,
`2` Stochastic RSI, `3` Williams %R, `4` CCI. They differ in where the pivots are found.

| Parameter          | `pivot_divergence` | `oscillator_pivot_divergence` |
| ------------------ | ------------------ | ----------------------------- |
| `left`, `right`    | 7, 7               | 5, 5                          |
| `min_distance`     | 10                 | 5                             |
| `max_distance`     | 120                | 60                            |
| `max_prior_pivots` | 5                  | 1                             |

`pivot_divergence` finds strict pivots in the bar lows and highs and reads the oscillator at the
pivot bar. `oscillator_pivot_divergence` finds strict pivots in the oscillator and reads the bar
low or high at the same bar. Each new pivot is compared
with up to `max_prior_pivots` earlier pivots of its type, `min_distance` to `max_distance` bars
back, and the best-scoring candidate is reported.

| Price       | Oscillator  | Alert                    |
| ----------- | ----------- | ------------------------ |
| lower low   | higher low  | `bull_divergence`        |
| higher high | lower high  | `bear_divergence`        |
| higher low  | lower low   | `bull_hidden_divergence` |
| lower high  | higher high | `bear_hidden_divergence` |

Alerts fire `right` bars after the pivot; strength is the quality score. `value` is the oscillator.
On event bars `extra` carries `pivot_price`, `previous_price`, `pivot_age`, `bars_between` and
`direction` (`1` or `-1`).

## Price gaps

`gap` reports a gap between two consecutive bars: the open beyond the previous bar's high or low
(`reference` `range`, the default) or beyond its close (`close`). The size is the distance from
that edge to the open, in price units (`size`) and in ATR of the previous bar (`size_atr`); the
previous bar's ATR is known at the open and does not contain the gap. A gap smaller than `min_atr`
ATR is not counted.

| Parameter   | Default |
| ----------- | ------- |
| `reference` | `range` |
| `atr_len`   | 14      |
| `min_atr`   | 0       |
| `max_bars`  | 100     |

`value` is `1` (gap up), `-1` (gap down) or `0`; a gap bar carries `gap_top`, `gap_bottom`, `size`
and `size_atr`. Every gap is followed on its own bar and the `max_bars` bars after it. While it is
open, each bar lists it under `open_<n>_direction`, `_top`, `_bottom`, `_fill` and `_bars`
(`n` from 1, the youngest first; `open_count` gaps in all), where `fill` is the fraction of the
gap the price has gone back into. It is closed on the first bar whose low (gap up) or high (gap
down) reaches the far edge, which can be the gap bar itself: that bar reports `closed_count` and
`closed_<n>_bars`, the bars since the gap bar. A gap still open after `max_bars` bars is dropped
without an event. Alerts: `gap_up`, `gap_down`, `gap_closed`.

`GapEngine::open_gaps()` and `closed_gaps()` return the same gaps as `Gap` values (`direction`,
`top`, `bottom`, `size_atr`, `bar`, `fill`, `closed_after`). The detector does not classify gaps
as common, breakaway, runaway or exhaustion gaps: those names are given in hindsight.
`data_requirements("gap")` carries the series properties that limit the result: a series without
a session boundary, contract rolls, adjusted prices and broker quotes.

## Point and figure

A point-and-figure chart has no time axis: a column of X records a rise, a column of O a fall, and
a new column begins only after the price has turned by `reversal` boxes of `box_size` price units.
`point_and_figure(prices, box_size, reversal)` returns the chart of a price sequence as `PnfChart`;
`PnfChart::push` and `push_high_low` build one step by step.

```rust
use kestrel_chartkit::point_and_figure;

let prices = [120.0, 100.0, 111.0, 104.0, 108.0, 101.0, 109.0];
let chart = point_and_figure(&prices, 1.0, 3);
for column in chart.columns() {
    println!("{} {} to {}", column.direction.symbol(), column.bottom, column.top);
}
```

A box is named by its grid line, a whole multiple of the box size, and is filled once the price
has reached that line: a rising price fills up to the line at or below it, a falling price down to
the line at or above it. An X column whose highest box is `h` is extended by a price that reaches
`h + 1`; otherwise a price that reaches `h - reversal` opens an O column from `h - 1` down. O
columns mirror this. Every reversal opens a new column, and the first column starts at the box of
the first price. `PnfColumn` carries `direction`, `top` and `bottom` (grid lines in price units),
`top_box` and `bottom_box` (their numbers) and `first_index`/`last_index`, the positions in the
input that opened and last extended it.

`PnfChart::horizontal_count(first, last)` is the count of the Wyckoff method between two columns
of the same kind, both included: `columns` and `columns_on_line` (those with a box on the count
line), `count_line` (the lowest box of the later column, the highest for X columns), `extreme`,
`effect = columns * reversal * box_size`, `effect_on_line` and the targets `extreme + effect` and
`count_line + effect` (minus for a count over X columns). Which columns end a range is the
reader's choice, and the result changes with the box size and the reversal.

The indicator `point_and_figure` feeds the chart from bars and reports the current column on
every bar.

| Parameter  | Default |
| ---------- | ------- |
| `box_size` | 1       |
| `reversal` | 3       |
| `method`   | `close` |

`method` `close` reads the close, `high_low` the high and the low: the bar is read in the
direction of the column first, so one bar never extends a column and reverses it. `value` is `1`
in an X column, `-1` in an O column and `0` before the first; `extra` carries `column` (its
number, from 1), `top`, `bottom` and `boxes`. Since a column only grows in its own direction, the
last bar of each column number holds its final extent. Alerts: `pnf_new_x_column`,
`pnf_new_o_column`. The default box size of 1 has to be set to the price level of the series.
`PointAndFigureEngine::chart()` returns the `PnfChart`.
