//! Indicator contracts (plan 62, pilot): SMA, RSI, ATR and the order block, each run bar by bar
//! against a complete expected sequence from `tests/fixtures/contract_pilot.txt`.
//!
//! Not specified in the pilot (and therefore not checked here): the RSI context
//! line with its divergences and the exhaustion alerts — both need more history than the cases
//! carry —, the ATR smoothing modes other than Wilder, and source mapping.

use super::{assert_holds, assert_rejected, Coverage, Status::Specified};
use crate::common::contract::{check, load, ContractCase, ExpectedArtifact};
use kestrel_chartkit::IndicatorUnit;

const FIXTURE: &str = include_str!("../fixtures/contract_pilot.txt");

fn case(name: &str, indicator: &str, unit: IndicatorUnit) -> ContractCase {
    load(FIXTURE, name, indicator, unit)
}

pub const PENDING: &[&str] = &[];

pub const COVERAGE: &[Coverage] = &[
    Coverage::full("sma"),
    Coverage {
        indicator: "rsi",
        values: Specified,
        alerts: super::Status::Partial(
            "extreme and mid crosses; divergence and exhaustion need more history than the cases",
        ),
        configuration: Specified,
    },
    Coverage::full("atr"),
    Coverage::full("order_block"),
];

// --- SMA -------------------------------------------------------------------------------------

#[test]
fn sma_rising() {
    assert_holds(&case("sma_rising", "sma", IndicatorUnit::Price));
}

#[test]
fn sma_single() {
    assert_holds(&case("sma_single", "sma", IndicatorUnit::Price));
}

#[test]
fn sma_constant() {
    assert_holds(&case("sma_constant", "sma", IndicatorUnit::Price));
}

#[test]
fn sma_rejects_invalid_configuration() {
    assert_rejected("sma", &[("period", 0.0)]);
    assert_rejected("sma", &[("period", 2.5)]);
    assert_rejected("sma", &[("period", f64::NAN)]);
    assert_rejected("sma", &[("peroid", 3.0)]);
}

// --- RSI -------------------------------------------------------------------------------------

#[test]
fn rsi_rawline() {
    assert_holds(&case("rsi_rawline", "rsi", IndicatorUnit::Ratio));
}

#[test]
fn rsi_defaults() {
    assert_holds(&case("rsi_defaults", "rsi", IndicatorUnit::Ratio));
}

/// Plan 52: oversold 0 has no scale; a minimum exactly on it is reached, not exceeded: strength 0.
#[test]
fn rsi_zero_oversold() {
    assert_holds(&case("rsi_zero_oversold", "rsi", IndicatorUnit::Ratio));
}

#[test]
fn rsi_flatrise() {
    assert_holds(&case("rsi_flatrise", "rsi", IndicatorUnit::Ratio));
}

#[test]
fn rsi_rejects_invalid_configuration() {
    assert_rejected("rsi", &[("rsi_len", 0.0)]);
    assert_rejected("rsi", &[("oversold", 80.0), ("overbought", 70.0)]);
    assert_rejected("rsi", &[("overbought", 120.0)]);
    assert_rejected("rsi", &[("period", 14.0)]);
}

// --- ATR -------------------------------------------------------------------------------------

#[test]
fn atr_gaps() {
    assert_holds(&case("atr_gaps", "atr", IndicatorUnit::Ratio));
}

#[test]
fn atr_rejects_invalid_configuration() {
    assert_rejected("atr", &[("atr_len", 0.0)]);
    assert_rejected("atr", &[("smoothing", 4.0)]);
    assert_rejected("atr", &[("length", 14.0)]);
}

// --- Order block -----------------------------------------------------------------------------

#[test]
fn order_block_cycle() {
    assert_holds(&case(
        "order_block_cycle",
        "order_block",
        IndicatorUnit::Unitless,
    ));
}

#[test]
fn order_block_rejects_invalid_configuration() {
    assert_rejected("order_block", &[("atr_len", 0.0)]);
    assert_rejected("order_block", &[("min_disp", 0.0)]);
    assert_rejected("order_block", &[("min_displacement", 1.0)]);
}

// --- The check itself ------------------------------------------------------------------------
//
// A contract test is only worth something if a wrong expectation fails it. Each mutation changes
// the expected side of a passing case, never the implementation.

fn fails(case: &ContractCase, what: &str) {
    assert!(!check(case).is_empty(), "mutation not detected: {what}");
}

#[test]
fn contract_detects_a_wrong_value() {
    let mut c = case("sma_rising", "sma", IndicatorUnit::Price);
    c.expected[3].output.as_mut().unwrap().value += 1e-6;
    fails(&c, "value off by 1e-6");
}

#[test]
fn contract_detects_a_missing_field() {
    let mut c = case("atr_gaps", "atr", IndicatorUnit::Ratio);
    let bar = c
        .expected
        .iter_mut()
        .rev()
        .find(|b| b.output.is_some())
        .unwrap();
    bar.output.as_mut().unwrap().extra.remove("raw");
    fails(&c, "extra[raw] produced but not expected");

    let mut c = case("atr_gaps", "atr", IndicatorUnit::Ratio);
    let bar = c
        .expected
        .iter_mut()
        .rev()
        .find(|b| b.output.is_some())
        .unwrap();
    bar.output
        .as_mut()
        .unwrap()
        .extra
        .insert("upper".into(), 1.0);
    fails(&c, "required field missing from the output");
}

#[test]
fn contract_detects_a_wrong_alert_direction() {
    let mut c = case("order_block_cycle", "order_block", IndicatorUnit::Unitless);
    let bar = c
        .expected
        .iter_mut()
        .find(|b| b.has_alert("bullish_order_block"))
        .unwrap();
    let at = bar
        .alerts
        .iter()
        .position(|(kind, _)| kind == "bullish_order_block")
        .unwrap();
    bar.alerts[at].0 = "bearish_order_block".into();
    fails(&c, "bullish alert expected as bearish");
}

#[test]
fn contract_detects_a_shifted_first_output() {
    let mut c = case("rsi_rawline", "rsi", IndicatorUnit::Ratio);
    let first = c.expected.iter().position(|b| b.output.is_some()).unwrap();
    c.expected[first].output = None;
    fails(&c, "first output one bar later");
}

#[test]
fn contract_detects_a_wrong_unit_and_configuration() {
    fails(&case("sma_rising", "sma", IndicatorUnit::Ratio), "unit");

    let mut c = case("sma_rising", "sma", IndicatorUnit::Price);
    c.params.insert("period".into(), 0.0);
    fails(&c, "inadmissible configuration");
}

// Alerts are a multiset: two alerts of one kind on a bar stay two (the helper once merged them
// into one entry per kind, which hid exactly this).

const VOLUME_FIXTURE: &str = include_str!("../fixtures/contract_volume.txt");
const STRUCTURE_FIXTURE: &str = include_str!("../fixtures/contract_structure.txt");

/// The bar of `case` with the most alerts of one kind, and that count.
fn bar_with_repeated_alert(case: &ContractCase) -> (usize, String, usize) {
    case.expected
        .iter()
        .enumerate()
        .flat_map(|(bar, b)| {
            b.alerts.iter().map(move |(kind, _)| {
                let count = b.alerts.iter().filter(|(k, _)| k == kind).count();
                (bar, kind.clone(), count)
            })
        })
        .max_by_key(|(_, _, count)| *count)
        .unwrap()
}

#[test]
fn contract_keeps_two_alerts_of_one_kind_on_a_bar() {
    for (fixture, name, indicator, unit) in [
        (
            VOLUME_FIXTURE,
            "persistent_volume_profile_small",
            "persistent_volume_profile",
            IndicatorUnit::Price,
        ),
        (
            STRUCTURE_FIXTURE,
            "liquidity_pools_defaults",
            "liquidity_pools",
            IndicatorUnit::Unitless,
        ),
    ] {
        let case = load(fixture, name, indicator, unit);
        let (bar, kind, count) = bar_with_repeated_alert(&case);
        assert!(count >= 2, "{name}: no bar with two alerts of one kind");
        assert!(check(&case).is_empty(), "{name}: the contract holds");

        // One of the two dropped from the contract: the indicator's second alert is unexpected.
        let mut fewer = case.clone();
        let at = fewer.expected[bar]
            .alerts
            .iter()
            .position(|(k, _)| *k == kind)
            .unwrap();
        fewer.expected[bar].alerts.remove(at);
        fails(
            &fewer,
            &format!("{name}: second {kind} not in the contract"),
        );

        // One more than the indicator raises: an alert the contract has and the run lacks.
        let mut more = case.clone();
        let strength = more.expected[bar].alerts[at].1;
        more.expected[bar].alerts.push((kind.clone(), strength));
        fails(&more, &format!("{name}: a third {kind} expected"));
    }
}

#[test]
fn contract_detects_a_wrong_strength_among_equal_kinds() {
    let mut case = load(
        VOLUME_FIXTURE,
        "persistent_volume_profile_small",
        "persistent_volume_profile",
        IndicatorUnit::Price,
    );
    let (bar, kind, _) = bar_with_repeated_alert(&case);
    let at = case.expected[bar]
        .alerts
        .iter()
        .position(|(k, _)| *k == kind)
        .unwrap();
    case.expected[bar].alerts[at].1 += 0.1;
    fails(&case, "a strength off by 0.1");
}

// `signal` and `artifacts` are optional like `state`: stated, they are checked; left out, they
// are not. No catalog indicator publishes a `signal`, so what is checkable is that an expectation
// the output cannot meet is a deviation.

#[test]
fn contract_detects_an_expected_signal_the_output_lacks() {
    let mut c = case("sma_rising", "sma", IndicatorUnit::Price);
    assert!(check(&c).is_empty());
    c.expected[3].output.as_mut().unwrap().signal = Some(1.0);
    fails(&c, "signal expected, output has none");
}

fn extended_profile(bars_checked: bool) -> ContractCase {
    let mut c = load(
        VOLUME_FIXTURE,
        "extended_volume_profile_artifacts_5_10",
        "extended_volume_profile",
        IndicatorUnit::Price,
    );
    assert!(check(&c).is_empty());
    if !bars_checked {
        for bar in &mut c.expected {
            if let Some(output) = bar.output.as_mut() {
                output.artifacts = None;
            }
        }
    }
    c
}

fn first_artifacts(c: &mut ContractCase) -> &mut Vec<ExpectedArtifact> {
    c.expected
        .iter_mut()
        .find_map(|b| b.output.as_mut())
        .and_then(|o| o.artifacts.as_mut())
        .unwrap()
}

#[test]
fn contract_detects_wrong_missing_and_extra_artifacts() {
    let mut wrong = extended_profile(true);
    *first_artifacts(&mut wrong)[0]
        .numbers
        .get_mut("poc")
        .unwrap() += 1e-6;
    fails(&wrong, "a POC off by 1e-6");

    let mut renamed = extended_profile(true);
    first_artifacts(&mut renamed)[0].label = "profile:other".into();
    fails(&renamed, "a profile of another kind");

    let mut missing = extended_profile(true);
    first_artifacts(&mut missing).pop();
    fails(
        &missing,
        "the last artifact left out (the actual one is unexpected)",
    );

    let mut extra = extended_profile(true);
    let copy = first_artifacts(&mut extra)[0].clone();
    first_artifacts(&mut extra).push(copy);
    fails(&extra, "an artifact the indicator does not emit");

    let mut empty = extended_profile(true);
    first_artifacts(&mut empty).clear();
    fails(&empty, "no artifacts stated on a bar that has some");

    let mut shifted = extended_profile(true);
    *first_artifacts(&mut shifted)[0]
        .numbers
        .get_mut("to")
        .unwrap() += 900.0;
    fails(&shifted, "a window bound one bar later");
}

#[test]
fn artifacts_are_unchecked_where_the_case_states_none() {
    assert!(check(&extended_profile(false)).is_empty());
}
