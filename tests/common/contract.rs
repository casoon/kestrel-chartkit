//! Contract cases (plan 62): a complete expected run of one indicator, read from a generated
//! fixture (`reference/kestrel_reference/fixtures/contract_*.py`).
//!
//! A case fixes the input bars and parameters and, for every bar, whether an output exists, its
//! value, every `extra` field (and that there are no others), `secondary`, and the full multiset of
//! alerts with their strength (two alerts of one kind on a bar stay two). `signal`, `state` and
//! `artifacts` are optional: a case that writes none leaves that field unchecked, a case that
//! writes it fixes it on that bar. [`check`] runs the indicator built through the registry, repeats
//! the run after `reset`, and returns every deviation as a line naming case, bar, timestamp,
//! field, expected, actual and tolerance — the caller asserts the list is empty, the mutation
//! tests that it is not.

use std::collections::{BTreeMap, HashMap};

use kestrel_chartkit::artifact::Artifact;
use kestrel_chartkit::indicator::registry::build_checked;
use kestrel_chartkit::indicator::{Indicator, IndicatorOutput};
use kestrel_chartkit::model::Bar;
use kestrel_chartkit::{output_unit, IndicatorUnit};

/// Spacing of the case bars, in seconds, for a case without a `time` column.
const BAR_SECONDS: i64 = 900;

/// One artifact as the contract states it: a label naming what it is and its numbers.
///
/// Written in a cell as `label@key=value,key=value`, several joined by `|` (see [`describe`] for
/// the labels and keys of each artifact kind). An expected key must be present and match; keys the
/// artifact carries beyond them are not checked.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedArtifact {
    pub label: String,
    pub numbers: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedOutput {
    pub value: f64,
    pub secondary: Option<f64>,
    /// `None`: not part of the contract, not checked.
    pub signal: Option<f64>,
    pub state: Option<String>,
    /// `None`: not part of the contract. `Some`: the artifacts of this bar as a multiset, so an
    /// empty list means the output carries none.
    pub artifacts: Option<Vec<ExpectedArtifact>>,
    pub extra: BTreeMap<String, f64>,
}

/// The alerts of a bar as a multiset of (kind, strength): the order does not matter, the count does.
pub type Alerts = Vec<(String, f64)>;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExpectedBar {
    pub output: Option<ExpectedOutput>,
    pub alerts: Alerts,
}

impl ExpectedBar {
    pub fn has_alert(&self, kind: &str) -> bool {
        self.alerts.iter().any(|(k, _)| k == kind)
    }

    /// The alert kinds of the bar, in the order of the contract (a kind twice if it fires twice).
    pub fn alert_kinds(&self) -> Vec<&str> {
        self.alerts.iter().map(|(k, _)| k.as_str()).collect()
    }
}

/// The artifact in the vocabulary of the contract.
///
/// - `Pivot`: label `pivot:high` / `pivot:low`; `ts`, `price`, `confirmed` (1/0).
/// - `Zone`: label `zone:<kind>`; `top`, `bottom`, `strength`, `touches`, and `from`/`to` when set.
/// - `Profile`: label `profile:<kind>`; `bins` (count), `poc`, `vah`, `val`, and `from`/`to` when set.
/// - `Scenario`: label `scenario:<name>:<stage>`; `progress`, `invalidated` (1/0).
pub fn describe(artifact: &Artifact) -> ExpectedArtifact {
    let mut numbers = BTreeMap::new();
    let mut put = |key: &str, value: f64| {
        numbers.insert(key.to_string(), value);
    };
    let label = match artifact {
        Artifact::Pivot(p) => {
            put("ts", p.timestamp as f64);
            put("price", p.price);
            put("confirmed", f64::from(u8::from(p.confirmed)));
            format!("pivot:{}", if p.is_high { "high" } else { "low" })
        }
        Artifact::Zone(z) => {
            put("top", z.price_top);
            put("bottom", z.price_bottom);
            put("strength", z.strength);
            put("touches", f64::from(z.touches));
            if let Some((from, to)) = z.span() {
                put("from", from as f64);
                put("to", to as f64);
            }
            format!("zone:{}", z.kind)
        }
        Artifact::Profile(p) => {
            put("bins", p.bins.len() as f64);
            put("poc", p.poc);
            put("vah", p.value_area_high);
            put("val", p.value_area_low);
            if let Some((from, to)) = p.span() {
                put("from", from as f64);
                put("to", to as f64);
            }
            format!("profile:{}", p.kind)
        }
        Artifact::Scenario(s) => {
            put("progress", s.progress);
            put("invalidated", f64::from(u8::from(s.invalidated)));
            format!("scenario:{}:{}", s.name, s.stage)
        }
        other => panic!("contract helper does not describe the artifact {other:?}"),
    };
    ExpectedArtifact { label, numbers }
}

fn parse_artifacts(case: &str, row: usize, cell: &str) -> Vec<ExpectedArtifact> {
    cell.split('|')
        .map(|item| {
            let (label, numbers) = item
                .split_once('@')
                .unwrap_or_else(|| panic!("case {case}: row {row}: artifact `{item}` has no `@`"));
            let numbers = numbers
                .split(',')
                .map(|pair| {
                    let (key, value) = pair.split_once('=').unwrap_or_else(|| {
                        panic!("case {case}: row {row}: artifact number `{pair}`")
                    });
                    let value = value.parse().unwrap_or_else(|_| {
                        panic!("case {case}: row {row}: artifact number `{pair}`")
                    });
                    (key.to_string(), value)
                })
                .collect();
            ExpectedArtifact {
                label: label.to_string(),
                numbers,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct ContractCase {
    pub name: String,
    pub indicator: String,
    pub unit: IndicatorUnit,
    pub params: HashMap<String, f64>,
    pub bars: Vec<Bar>,
    pub tolerance: f64,
    pub expected: Vec<ExpectedBar>,
}

/// The case `name` from `fixture`, for `indicator` with the declared output `unit`.
///
/// Scalar lines `<case>_tolerance`, `<case>_bars`, `<case>_param_<key>`; then the table headed
/// `@<case> open high low close volume [time] <columns...>` with one row per bar and `-` for an
/// absent column; a case without `time` has its bars `BAR_SECONDS` apart from `BAR_SECONDS` on
/// (format written by `render_contract` in `reference/kestrel_reference/fixture.py`).
/// Every scalar key under the case prefix and every column must be understood; anything else
/// panics, so a generator typo or a case name that prefixes another cannot drop expectations.
pub fn load(fixture: &str, name: &str, indicator: &str, unit: IndicatorUnit) -> ContractCase {
    let prefix = format!("{name}_");
    let table_head = format!("@{name} ");
    let mut params = HashMap::new();
    let mut count = None;
    let mut tolerance = None;
    let mut columns: Option<Vec<String>> = None;
    let mut bars = Vec::new();
    let mut expected = Vec::new();
    let mut lines = fixture.lines();
    while let Some(line) = lines.next() {
        if let Some(head) = line.strip_prefix(&table_head) {
            let head: Vec<String> = head.split(' ').map(str::to_string).collect();
            assert_eq!(
                head[..5],
                ["open", "high", "low", "close", "volume"],
                "case {name}: table must start with the bar columns"
            );
            let rows = count.unwrap_or_else(|| panic!("case {name}: table before `bars`"));
            let timed = head.get(5).is_some_and(|column| column == "time");
            for i in 1..=rows {
                let row = lines
                    .next()
                    .unwrap_or_else(|| panic!("case {name}: row {i} missing"));
                let cells: Vec<&str> = row.split(' ').collect();
                assert_eq!(cells.len(), head.len(), "case {name}: row {i} width");
                let number = |cell: &str| -> Option<f64> {
                    (cell != "-").then(|| {
                        cell.parse()
                            .unwrap_or_else(|_| panic!("case {name}: row {i}: `{cell}`"))
                    })
                };
                let bar = |k: usize| {
                    number(cells[k]).unwrap_or_else(|| panic!("case {name}: row {i} bar field"))
                };
                bars.push(Bar::new(
                    if timed {
                        cells[5]
                            .parse::<f64>()
                            .unwrap_or_else(|_| panic!("case {name}: row {i}: time"))
                            as i64
                    } else {
                        i as i64 * BAR_SECONDS
                    },
                    bar(0),
                    bar(1),
                    bar(2),
                    bar(3),
                    bar(4),
                ));
                let mut out = ExpectedBar::default();
                let mut output = ExpectedOutput {
                    value: f64::NAN,
                    secondary: None,
                    signal: None,
                    state: None,
                    artifacts: None,
                    extra: BTreeMap::new(),
                };
                let mut has_output = false;
                let mut artifacts_written = false;
                for (column, cell) in head.iter().zip(&cells).skip(5 + usize::from(timed)) {
                    if column == "state" {
                        if *cell != "-" {
                            output.state = Some(cell.to_string());
                        }
                        continue;
                    }
                    if column == "artifacts" {
                        // In a case with this column every output has its artifacts stated:
                        // `-` is the empty list.
                        if *cell != "-" {
                            artifacts_written = true;
                            output.artifacts = Some(parse_artifacts(name, i, cell));
                        }
                        continue;
                    }
                    if let Some(kind) = column.strip_prefix("alert:") {
                        if *cell != "-" {
                            for strength in cell.split('|') {
                                out.alerts.push((
                                    kind.to_string(),
                                    strength.parse().unwrap_or_else(|_| {
                                        panic!("case {name}: row {i}: alert `{cell}`")
                                    }),
                                ));
                            }
                        }
                        continue;
                    }
                    let Some(value) = number(cell) else {
                        continue;
                    };
                    if column == "value" {
                        output.value = value;
                        has_output = true;
                    } else if column == "secondary" {
                        output.secondary = Some(value);
                    } else if column == "signal" {
                        output.signal = Some(value);
                    } else if let Some(field) = column.strip_prefix("extra:") {
                        output.extra.insert(field.to_string(), value);
                    } else {
                        panic!("case {name}: unknown column `{column}`");
                    }
                }
                if has_output
                    && !artifacts_written
                    && head.iter().any(|column| column == "artifacts")
                {
                    output.artifacts = Some(Vec::new());
                }
                assert!(
                    has_output
                        || (output.secondary.is_none()
                            && output.signal.is_none()
                            && output.state.is_none()
                            && !artifacts_written
                            && output.extra.is_empty()),
                    "case {name}: row {i} has output fields without a value"
                );
                out.output = has_output.then_some(output);
                expected.push(out);
            }
            columns = Some(head);
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        let value: f64 = value
            .parse()
            .unwrap_or_else(|_| panic!("{key}: not a number"));
        if rest == "bars" {
            count = Some(value as usize);
        } else if rest == "tolerance" {
            tolerance = Some(value);
        } else if let Some(param) = rest.strip_prefix("param_") {
            params.insert(param.to_string(), value);
        } else {
            panic!("{key}: unknown contract key");
        }
    }
    assert!(columns.is_some(), "case {name}: not in the fixture");
    ContractCase {
        name: name.to_string(),
        indicator: indicator.to_string(),
        unit,
        params,
        bars,
        tolerance: tolerance.unwrap_or_else(|| panic!("case {name}: no tolerance")),
        expected,
    }
}

/// One run: per bar the output and the alerts (kind, strength).
type Run = Vec<(Option<IndicatorOutput>, Alerts)>;

fn run(indicator: &mut Box<dyn Indicator>, bars: &[Bar]) -> Run {
    bars.iter()
        .map(|bar| {
            let output = indicator.on_bar(bar);
            let alerts = indicator
                .alerts()
                .into_iter()
                .map(|a| (a.kind, a.strength))
                .collect();
            (output, alerts)
        })
        .collect()
}

/// Every deviation of `case` from its contract; empty when the case holds.
///
/// Checked areas: the configuration builds; the declared unit; `warmup_period()` is the bar of
/// the first expected output; per bar presence, value, `secondary`, the exact set of `extra`
/// fields and their values, the exact multiset of alerts with their strength, and where the case
/// states them `signal`, `state` and `artifacts`; after `reset` the identical run again.
pub fn check(case: &ContractCase) -> Vec<String> {
    let mut failures = Vec::new();
    let context = format!(
        "{} ({} {:?})",
        case.name,
        case.indicator,
        sorted(&case.params)
    );
    let mut indicator = match build_checked(&case.indicator, &case.params) {
        Ok(indicator) => indicator,
        Err(error) => return vec![format!("{context}: configuration rejected: {error}")],
    };

    let unit = output_unit(&case.indicator);
    if unit != case.unit {
        failures.push(format!(
            "{context}: unit expected {:?}, actual {unit:?}",
            case.unit
        ));
    }

    if let Some(first) = case.expected.iter().position(|b| b.output.is_some()) {
        let warmup = indicator.warmup_period();
        // An indicator whose first output depends on the data declares the earliest bar it can
        // come (see `PATH_DEPENDENT_FIRST_OUTPUT`).
        let path_dependent = super::PATH_DEPENDENT_FIRST_OUTPUT.contains(&case.indicator.as_str());
        let breach = if path_dependent {
            warmup > first + 1
        } else {
            warmup != first + 1
        };
        if breach {
            failures.push(format!(
                "{context}: warmup_period expected {} (bar of the first output), actual {warmup}",
                first + 1
            ));
        }
    }

    let first_run = run(&mut indicator, &case.bars);
    for (i, ((actual, alerts), expected)) in first_run.iter().zip(&case.expected).enumerate() {
        let at = format!("{context} bar {} (ts {})", i + 1, case.bars[i].timestamp);
        compare_output(
            &at,
            actual.as_ref(),
            expected.output.as_ref(),
            case.tolerance,
            &mut failures,
        );
        compare_alerts(&at, alerts, &expected.alerts, case.tolerance, &mut failures);
    }

    indicator.reset();
    let second_run = run(&mut indicator, &case.bars);
    if second_run != first_run {
        let bar = first_run
            .iter()
            .zip(&second_run)
            .position(|(a, b)| a != b)
            .map_or(0, |i| i + 1);
        failures.push(format!(
            "{context}: run after reset differs from bar {bar} on"
        ));
    }
    failures
}

fn compare_output(
    at: &str,
    actual: Option<&IndicatorOutput>,
    expected: Option<&ExpectedOutput>,
    tolerance: f64,
    failures: &mut Vec<String>,
) {
    let (actual, expected) = match (actual, expected) {
        (None, None) => return,
        (Some(a), None) => {
            failures.push(format!(
                "{at}: output expected none, actual value {}",
                a.value
            ));
            return;
        }
        (None, Some(e)) => {
            failures.push(format!(
                "{at}: output expected value {}, actual none",
                e.value
            ));
            return;
        }
        (Some(a), Some(e)) => (a, e),
    };
    compare_number(
        at,
        "value",
        actual.value,
        expected.value,
        tolerance,
        failures,
    );
    match (actual.secondary, expected.secondary) {
        (None, None) => {}
        (Some(a), Some(e)) => compare_number(at, "secondary", a, e, tolerance, failures),
        (a, e) => failures.push(format!("{at}: secondary expected {e:?}, actual {a:?}")),
    }
    // A case that writes no state leaves it unchecked: most indicators publish none, and a few
    // publish one their cases do not pin. The same holds for `signal` and `artifacts`.
    if expected.state.is_some() && actual.state != expected.state {
        failures.push(format!(
            "{at}: state expected {:?}, actual {:?}",
            expected.state, actual.state
        ));
    }
    match (expected.signal, actual.signal) {
        (None, _) => {}
        (Some(e), Some(a)) => compare_number(at, "signal", a, e, tolerance, failures),
        (Some(e), None) => failures.push(format!("{at}: signal expected {e}, missing")),
    }
    if let Some(expected_artifacts) = &expected.artifacts {
        compare_artifacts(
            at,
            &actual.artifacts,
            expected_artifacts,
            tolerance,
            failures,
        );
    }
    for (key, expected_value) in &expected.extra {
        match actual.extra.get(key) {
            Some(&a) => compare_number(
                at,
                &format!("extra[{key}]"),
                a,
                *expected_value,
                tolerance,
                failures,
            ),
            None => failures.push(format!(
                "{at}: extra[{key}] expected {expected_value}, missing"
            )),
        }
    }
    for (key, value) in sorted(&actual.extra) {
        if !expected.extra.contains_key(&key) {
            failures.push(format!("{at}: extra[{key}] not expected, actual {value}"));
        }
    }
}

/// Multiset comparison: each expected alert needs its own actual alert of that kind within the
/// tolerance, and every actual alert without a partner is a deviation. Two alerts of one kind on
/// a bar therefore stay two; a missing or an extra one fails.
fn compare_alerts(
    at: &str,
    actual: &Alerts,
    expected: &Alerts,
    tolerance: f64,
    failures: &mut Vec<String>,
) {
    let mut unmatched: Vec<&(String, f64)> = actual.iter().collect();
    for (kind, strength) in expected {
        let partner = unmatched
            .iter()
            .position(|(k, a)| k == kind && within(*a, *strength, tolerance));
        match partner {
            Some(index) => {
                unmatched.remove(index);
            }
            None => {
                let same_kind: Vec<f64> = unmatched
                    .iter()
                    .filter(|(k, _)| k == kind)
                    .map(|(_, a)| *a)
                    .collect();
                failures.push(if same_kind.is_empty() {
                    format!("{at}: alert {kind} expected (strength {strength}), missing")
                } else {
                    format!(
                        "{at}: alert {kind} strength expected {strength}, actual {same_kind:?}, tolerance {:e}",
                        tolerance * strength.abs().max(1.0)
                    )
                });
            }
        }
    }
    for (kind, strength) in unmatched {
        failures.push(format!(
            "{at}: alert {kind} not expected (strength {strength})"
        ));
    }
}

/// Multiset comparison of artifacts by label and numbers, like [`compare_alerts`]. Numbers the
/// contract does not name are not checked.
fn compare_artifacts(
    at: &str,
    actual: &[Artifact],
    expected: &[ExpectedArtifact],
    tolerance: f64,
    failures: &mut Vec<String>,
) {
    let described: Vec<ExpectedArtifact> = actual.iter().map(describe).collect();
    let mut unmatched: Vec<&ExpectedArtifact> = described.iter().collect();
    for want in expected {
        let partner = unmatched.iter().position(|have| {
            have.label == want.label
                && want.numbers.iter().all(|(key, value)| {
                    have.numbers
                        .get(key)
                        .is_some_and(|actual| within(*actual, *value, tolerance))
                })
        });
        match partner {
            Some(index) => {
                unmatched.remove(index);
            }
            None => {
                let candidates: Vec<&BTreeMap<String, f64>> = unmatched
                    .iter()
                    .filter(|have| have.label == want.label)
                    .map(|have| &have.numbers)
                    .collect();
                failures.push(format!(
                    "{at}: artifact {} {:?} expected, {}",
                    want.label,
                    want.numbers,
                    if candidates.is_empty() {
                        "missing".to_string()
                    } else {
                        format!("actual {candidates:?}")
                    }
                ));
            }
        }
    }
    for have in unmatched {
        failures.push(format!(
            "{at}: artifact {} {:?} not expected",
            have.label, have.numbers
        ));
    }
}

fn within(actual: f64, expected: f64, tolerance: f64) -> bool {
    // Written so that a NaN on either side counts as a deviation.
    (actual - expected).abs() <= tolerance * expected.abs().max(1.0)
}

fn compare_number(
    at: &str,
    field: &str,
    actual: f64,
    expected: f64,
    tolerance: f64,
    failures: &mut Vec<String>,
) {
    let bound = tolerance * expected.abs().max(1.0);
    if !within(actual, expected, tolerance) {
        failures.push(format!(
            "{at}: {field} expected {expected}, actual {actual}, tolerance {bound:e}"
        ));
    }
}

fn sorted(map: &HashMap<String, f64>) -> Vec<(String, f64)> {
    let mut entries: Vec<_> = map.iter().map(|(k, v)| (k.clone(), *v)).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}
