//! One definition per indicator (plan 49): name, aliases, description, parameters and
//! construction in one place, from which the registry's lookups are answered.
//!
//! A parameter is described once as a [`ParamSpec`]. Both registry entry points — the `f64` map
//! of [`super::registry::build_checked`] and the typed map of [`super::registry::build_typed`] —
//! resolve their input the same way into [`ResolvedParams`]: unknown keys are
//! rejected, then every given value is checked for its type (and a choice for its option), then
//! for its range, each pass in the order of the specs. The definition's `build` only reads
//! resolved, valid values.
//!
//! Every catalog indicator has a definition, listed per family under `definition/`; the
//! registry's lookups (`catalog`, `canonical_name`, `threshold_params`, `build_checked`,
//! `build_typed`) are answered from these lists.
//!
//! What is true of an indicator beyond its parameters is stated in its definition too, once: the
//! [`IndicatorFacts`] (unit and range of the output, how a requested price `source` is handled,
//! what the calculation needs from the series) and its [`Verification`]. `output_range`,
//! `output_unit`, `data_requirements`, `pair_requirements` and `build_typed` read them from
//! here; there is no second list by name.

use std::collections::HashMap;

use super::params::{ParamValue, TypedParams};
use super::registry::{IndicatorCatalogEntry, IndicatorInput, OutputRange, RegistryError};
use super::unit::IndicatorUnit;
use super::Indicator;
use crate::applicability::{DataRequirements, PairRequirements, StructureMethod};
use crate::model::Source;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// What a parameter accepts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParamKind {
    /// A whole number in `min..=max`.
    Count {
        default: usize,
        min: usize,
        max: usize,
    },
    /// A finite number in `min..=max`.
    Number { default: f64, min: f64, max: f64 },
    /// One of `options`, by name in the typed map (case-insensitive). With `numeric`, the `f64`
    /// map selects it by its position in `options` instead; without, the choice exists only in
    /// the typed map.
    Choice {
        default: &'static str,
        options: &'static [&'static str],
        numeric: bool,
    },
    /// A point in time, Unix seconds, typed map only; no default.
    Timestamp,
    /// The price the indicator reads, typed map only. Declaring it means the indicator handles
    /// `source` itself: `build_typed` then skips its generic source handling (the compatibility
    /// checks and the [`SourceMapped`](super::source_mapped::SourceMapped) wrapper).
    Source { default: Source },
}

/// One parameter of an indicator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub kind: ParamKind,
    /// What the parameter does, for a consumer that shows it.
    pub meaning: &'static str,
    /// The parameter is a threshold on the output's scale (see `registry::threshold_params`).
    pub threshold: bool,
    /// A deprecated name still accepted for this parameter. Given alone it is validated under its
    /// own name; given beside the parameter with a different value it is a conflict.
    pub legacy_alias: Option<&'static str>,
    /// For a number whose valid range depends on a choice: the choice parameter and the range per
    /// option. Options not listed keep the spec's own range.
    pub range_by: Option<RangeBy>,
}

/// Ranges of a number per option of a choice (see [`ParamSpec::range_by`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeBy {
    pub choice: &'static str,
    pub ranges: &'static [(&'static str, f64, f64)],
}

impl ParamSpec {
    pub const fn count(name: &'static str, default: usize, min: usize, max: usize) -> Self {
        Self {
            name,
            kind: ParamKind::Count { default, min, max },
            meaning: "",
            threshold: false,
            legacy_alias: None,
            range_by: None,
        }
    }

    pub const fn number(name: &'static str, default: f64, min: f64, max: f64) -> Self {
        Self {
            name,
            kind: ParamKind::Number { default, min, max },
            meaning: "",
            threshold: false,
            legacy_alias: None,
            range_by: None,
        }
    }

    pub const fn choice(
        name: &'static str,
        default: &'static str,
        options: &'static [&'static str],
        numeric: bool,
    ) -> Self {
        Self {
            name,
            kind: ParamKind::Choice {
                default,
                options,
                numeric,
            },
            meaning: "",
            threshold: false,
            legacy_alias: None,
            range_by: None,
        }
    }

    pub const fn source(default: Source) -> Self {
        Self {
            name: "source",
            kind: ParamKind::Source { default },
            meaning: "",
            threshold: false,
            legacy_alias: None,
            range_by: None,
        }
    }

    pub const fn timestamp(name: &'static str) -> Self {
        Self {
            name,
            kind: ParamKind::Timestamp,
            meaning: "",
            threshold: false,
            legacy_alias: None,
            range_by: None,
        }
    }

    pub const fn meaning(mut self, meaning: &'static str) -> Self {
        self.meaning = meaning;
        self
    }

    pub const fn threshold(mut self) -> Self {
        self.threshold = true;
        self
    }

    pub const fn range_by(
        mut self,
        choice: &'static str,
        ranges: &'static [(&'static str, f64, f64)],
    ) -> Self {
        self.range_by = Some(RangeBy { choice, ranges });
        self
    }

    pub const fn legacy_alias(mut self, alias: &'static str) -> Self {
        self.legacy_alias = Some(alias);
        self
    }

    /// Whether the `f64` map can carry this parameter.
    pub fn in_f64_map(&self) -> bool {
        match self.kind {
            ParamKind::Count { .. } | ParamKind::Number { .. } => true,
            ParamKind::Choice { numeric, .. } => numeric,
            ParamKind::Timestamp | ParamKind::Source { .. } => false,
        }
    }

    /// The default as the `f64` map encodes it, if the map can carry the parameter.
    pub fn f64_default(&self) -> Option<f64> {
        match self.kind {
            ParamKind::Count { default, .. } => Some(default as f64),
            ParamKind::Number { default, .. } => Some(default),
            ParamKind::Choice {
                default,
                options,
                numeric: true,
            } => options.iter().position(|o| *o == default).map(|i| i as f64),
            ParamKind::Choice { .. } | ParamKind::Timestamp | ParamKind::Source { .. } => None,
        }
    }
}

/// A relation between two parameters, checked after every parameter is in range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Check {
    /// `lower` must be strictly smaller than `upper`.
    Less {
        lower: &'static str,
        upper: &'static str,
    },
    /// `times` times `value` must not exceed `limit`.
    AtMost {
        value: &'static str,
        times: usize,
        limit: &'static str,
    },
}

/// How `build_typed` treats a requested price `source` for an indicator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SourceHandling {
    /// The indicator reduces a bar to one scalar and reads `Source` natively; another source is
    /// mapped onto the bar by [`SourceMapped`](super::source_mapped::SourceMapped). Most read the
    /// close; `hlc3` (CCI, MFI, VWAP, anchored VWAP, WaveTrend) and `hl2` (Fisher Transform,
    /// Awesome Oscillator, Alligator) are the exceptions. A requested source is compared against
    /// this, not against the close: an explicit close on CCI must switch it off its native `hlc3`.
    Mapped(Source),
    /// The price source is fixed to the close by an explicit decision rather than by the math:
    /// mapping would compute a differently defined series under the same name (`efi` weighs a
    /// close-to-close change by the bar's volume; pairing it with a derived price needs its own
    /// documented contract). A non-close source is an error.
    FixedToClose,
    /// The indicator reads the genuine OHLC range (true range, pivots, volume at price, structure
    /// detection, ...); mapping would collapse `high == low == open == close` to the selected
    /// source and degenerate its math. A non-close source is an error; its native input is the
    /// whole bar.
    RangeDependent,
}

impl SourceHandling {
    /// The price the indicator reads natively.
    pub const fn native(self) -> Source {
        match self {
            Self::Mapped(source) => source,
            Self::FixedToClose | Self::RangeDependent => Source::Close,
        }
    }
}

/// What is true of an entry beyond its parameters: the unit and range of the primary output, how
/// a requested price source is handled and what the calculation needs from the series. Declared
/// once in the entry's definition; the by-name lookups (`output_unit`, `output_range`,
/// `data_requirements`, `pair_requirements`) read it from there.
///
/// Built from the unit, which has no default on purpose (a new entry must decide it), with the
/// rest named only where it differs from the plain case: `IndicatorFacts::ratio().bounded(0.0,
/// 100.0)`. A range left out is [`OutputRange::Unbounded`], "nothing is declared"; a source left
/// out is the close; requirements left out are none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndicatorFacts {
    /// The unit of the primary output.
    pub unit: IndicatorUnit,
    /// The range of the primary output.
    pub output_range: OutputRange,
    /// How a requested price source is handled.
    pub source: SourceHandling,
    /// What the calculation needs from the series beyond plain OHLC prices.
    pub data: DataRequirements,
    /// What the two series of a two-series entry must have in common; none for every other kind.
    pub pair: PairRequirements,
    /// The `extra` keys of the output. Empty means "not declared yet", not "there are none":
    /// `tests/output_extras_invariants.rs` lists the entries that emit keys without declaring them.
    pub extras: &'static [OutputField],
}

/// When an `extra` key is part of an output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputPresence {
    /// On every output, from the first one the indicator emits.
    FromFirstOutput,
    /// Only on some outputs: after a further warmup, or when an event or a state holds.
    Conditional,
}

/// One key of [`IndicatorOutput::extra`](super::IndicatorOutput::extra): what it holds, in which
/// unit, and when it is present. Declared in the entry's [`IndicatorFacts`]; a test runs the
/// entry over several series and fails when it emits a key that is not declared, or leaves out a
/// key declared [`OutputPresence::FromFirstOutput`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputField {
    pub key: &'static str,
    pub unit: IndicatorUnit,
    pub presence: OutputPresence,
    /// What the key holds, for a consumer that shows it.
    pub meaning: &'static str,
}

impl OutputField {
    /// A key present on every output.
    pub const fn always(key: &'static str, unit: IndicatorUnit, meaning: &'static str) -> Self {
        Self {
            key,
            unit,
            presence: OutputPresence::FromFirstOutput,
            meaning,
        }
    }

    /// A key present only on some outputs.
    pub const fn sometimes(key: &'static str, unit: IndicatorUnit, meaning: &'static str) -> Self {
        Self {
            key,
            unit,
            presence: OutputPresence::Conditional,
            meaning,
        }
    }
}

const NO_DATA_REQUIREMENTS: DataRequirements = DataRequirements {
    needs_real_volume: false,
    needs_trade_direction: false,
    session_sensitive: false,
    roll_sensitive: false,
    adjustment_sensitive: false,
    needs_liquidity_depth: false,
    structure_method: None,
};

impl IndicatorFacts {
    pub const fn new(unit: IndicatorUnit) -> Self {
        Self {
            unit,
            output_range: OutputRange::Unbounded,
            source: SourceHandling::Mapped(Source::Close),
            data: NO_DATA_REQUIREMENTS,
            pair: PairRequirements {
                same_price_adjustment: false,
                same_session: false,
            },
            extras: &[],
        }
    }

    /// Declares the `extra` keys of the output, see [`OutputField`].
    pub const fn extras(mut self, extras: &'static [OutputField]) -> Self {
        self.extras = extras;
        self
    }

    /// A price level on the scale of the bars.
    pub const fn price() -> Self {
        Self::new(IndicatorUnit::Price)
    }

    /// A dimensionless, bounded or normalized number.
    pub const fn ratio() -> Self {
        Self::new(IndicatorUnit::Ratio)
    }

    /// The instrument's volume units.
    pub const fn volume() -> Self {
        Self::new(IndicatorUnit::Volume)
    }

    /// No scale shared with the price or volume axis.
    pub const fn unitless() -> Self {
        Self::new(IndicatorUnit::Unitless)
    }

    /// The output cannot leave `min..=max` by construction.
    pub const fn bounded(mut self, min: f64, max: f64) -> Self {
        self.output_range = OutputRange::Bounded { min, max };
        self
    }

    /// Open on both sides, swinging around `center`.
    pub const fn centered(mut self, center: f64) -> Self {
        self.output_range = OutputRange::Centered { center };
        self
    }

    /// Never negative, open upwards.
    pub const fn non_negative(mut self) -> Self {
        self.output_range = OutputRange::NonNegative;
        self
    }

    /// Reads `hlc3` natively.
    pub const fn native_hlc3(mut self) -> Self {
        self.source = SourceHandling::Mapped(Source::Hlc3);
        self
    }

    /// Reads `hl2` natively.
    pub const fn native_hl2(mut self) -> Self {
        self.source = SourceHandling::Mapped(Source::Hl2);
        self
    }

    /// See [`SourceHandling::FixedToClose`].
    pub const fn source_fixed_to_close(mut self) -> Self {
        self.source = SourceHandling::FixedToClose;
        self
    }

    /// See [`SourceHandling::RangeDependent`].
    pub const fn range_dependent(mut self) -> Self {
        self.source = SourceHandling::RangeDependent;
        self
    }

    /// Needs real traded turnover, not an update count.
    pub const fn needs_real_volume(mut self) -> Self {
        self.data.needs_real_volume = true;
        self
    }

    /// Needs classified individual trades.
    pub const fn needs_trade_direction(mut self) -> Self {
        self.data.needs_trade_direction = true;
        self
    }

    /// The result depends on where the session is cut.
    pub const fn session_sensitive(mut self) -> Self {
        self.data.session_sensitive = true;
        self
    }

    /// The result depends on contract continuity.
    pub const fn roll_sensitive(mut self) -> Self {
        self.data.roll_sensitive = true;
        self
    }

    /// The result depends on historical levels matching what was traded.
    pub const fn adjustment_sensitive(mut self) -> Self {
        self.data.adjustment_sensitive = true;
        self
    }

    /// Needs market-depth information.
    pub const fn needs_liquidity_depth(mut self) -> Self {
        self.data.needs_liquidity_depth = true;
        self
    }

    /// A structure-counting method with requirements of its own, see [`StructureMethod`].
    pub const fn structure_method(mut self, method: StructureMethod) -> Self {
        self.data.structure_method = Some(method);
        self
    }

    /// The two series must share price adjustment and session.
    pub const fn same_adjustment_and_session(mut self) -> Self {
        self.pair = PairRequirements {
            same_price_adjustment: true,
            same_session: true,
        };
        self
    }
}

/// Whether an entry has passed the acceptance its kind requires (the ✅ and ❌ of
/// `INDICATOR_STATUS.md`, which a test holds against this).
///
/// A new entry starts [`Verification::Open`] with the reason it is not accepted yet, and becomes
/// [`Verification::Verified`] only once its acceptance is complete. A consumer that wants to
/// show only accepted results filters on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
pub enum Verification {
    /// Accepted.
    Verified,
    /// Not accepted yet; the reason, in a few words.
    Open(&'static str),
}

impl Verification {
    pub const fn is_verified(self) -> bool {
        matches!(self, Self::Verified)
    }
}

/// Everything the registry knows about one indicator.
pub struct IndicatorDefinition {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub description: &'static str,
    pub params: &'static [ParamSpec],
    pub checks: &'static [Check],
    /// Unit, range, source handling and data requirements.
    pub facts: IndicatorFacts,
    pub verification: Verification,
    pub build: fn(&ResolvedParams) -> Result<Box<dyn Indicator>, RegistryError>,
}

impl IndicatorDefinition {
    /// The catalog entry: name, description and the defaults of every parameter the `f64` map
    /// can carry.
    pub fn catalog_entry(&self) -> IndicatorCatalogEntry {
        IndicatorCatalogEntry {
            name: self.name,
            description: self.description,
            default_params: f64_defaults(self.params),
            input: IndicatorInput::Bars,
            verification: self.verification,
        }
    }

    /// The parameters that are thresholds on the output's scale, from the lowest default to the
    /// highest — independent of the spec order, which follows the order of validation.
    pub fn threshold_params(&self) -> Vec<&'static str> {
        let mut thresholds: Vec<&ParamSpec> = self.params.iter().filter(|p| p.threshold).collect();
        thresholds.sort_by(|a, b| {
            a.f64_default()
                .partial_cmp(&b.f64_default())
                .expect("finite defaults")
        });
        thresholds.into_iter().map(|p| p.name).collect()
    }

    /// Rejects the first key (in sorted order, so the error is reproducible) that is not one of
    /// the parameters; without `typed`, also the parameters the `f64` map cannot carry.
    /// `requested` is the name the caller used (an alias stays an alias in the error).
    pub fn reject_unknown<'a>(
        &self,
        requested: &str,
        keys: impl IntoIterator<Item = &'a String>,
        typed: bool,
    ) -> Result<(), RegistryError> {
        reject_unknown_keys(self.params, requested, keys, typed)
    }

    /// Whether the indicator reads `source` itself (see [`ParamKind::Source`]).
    pub fn reads_own_source(&self) -> bool {
        self.params
            .iter()
            .any(|p| matches!(p.kind, ParamKind::Source { .. }))
    }

    pub fn build_from_f64(
        &self,
        requested: &str,
        params: &HashMap<String, f64>,
    ) -> Result<Box<dyn Indicator>, RegistryError> {
        (self.build)(&resolve_f64_map(
            self.params,
            self.checks,
            requested,
            params,
        )?)
    }

    /// `source` is the price requested through `build_typed`'s generic source handling, for an
    /// indicator that needs to know it beside the wrapper (it is `None` for one that reads its
    /// own `source` parameter).
    pub fn build_from_typed(
        &self,
        requested: &str,
        params: &TypedParams,
        source: Option<Source>,
    ) -> Result<Box<dyn Indicator>, RegistryError> {
        (self.build)(&resolve(
            self.params,
            self.checks,
            requested,
            params,
            Input::Typed,
            source,
        )?)
    }
}

/// The defaults of every parameter in `specs` the `f64` map can carry, as a catalog entry lists
/// them.
pub(crate) fn f64_defaults(specs: &[ParamSpec]) -> HashMap<String, f64> {
    specs
        .iter()
        .filter_map(|p| p.f64_default().map(|d| (p.name.to_string(), d)))
        .collect()
}

/// See [`IndicatorDefinition::reject_unknown`].
fn reject_unknown_keys<'a>(
    specs: &[ParamSpec],
    requested: &str,
    keys: impl IntoIterator<Item = &'a String>,
    typed: bool,
) -> Result<(), RegistryError> {
    let accepted = |key: &str| {
        specs
            .iter()
            .any(|p| (p.name == key || p.legacy_alias == Some(key)) && (typed || p.in_f64_map()))
    };
    let mut keys: Vec<&String> = keys.into_iter().collect();
    keys.sort();
    match keys.into_iter().find(|k| !accepted(k)) {
        Some(key) => Err(RegistryError::UnknownParameter {
            parameter: key.clone(),
            indicator: requested.to_string(),
        }),
        None => Ok(()),
    }
}

/// Resolves an `f64` parameter map against `specs` and `checks` the way
/// [`IndicatorDefinition::build_from_f64`] does, for a definition with another build signature
/// (see [`super::other_input::InputDefinition`]).
pub(crate) fn resolve_f64_map(
    specs: &[ParamSpec],
    checks: &[Check],
    requested: &str,
    params: &HashMap<String, f64>,
) -> Result<ResolvedParams, RegistryError> {
    let input: TypedParams = params
        .iter()
        .map(|(k, v)| (k.clone(), ParamValue::Float(*v)))
        .collect();
    resolve(specs, checks, requested, &input, Input::F64Map, None)
}

/// A resolved parameter value.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Resolved {
    Count(usize),
    Number(f64),
    Choice(&'static str),
    Timestamp(Option<i64>),
    Source(Source),
}

/// The parameters of one build, each validated against its spec and defaulted where absent.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedParams {
    values: HashMap<&'static str, Resolved>,
    requested_source: Option<Source>,
}

impl ResolvedParams {
    /// The whole-number parameter `name`. Panics if the definition has no such count — a
    /// definition reading a parameter it does not declare is a programming error.
    pub fn count(&self, name: &str) -> usize {
        match self.values.get(name) {
            Some(Resolved::Count(v)) => *v,
            other => panic!("parameter {name} is not a declared count: {other:?}"),
        }
    }

    pub fn number(&self, name: &str) -> f64 {
        match self.values.get(name) {
            Some(Resolved::Number(v)) => *v,
            other => panic!("parameter {name} is not a declared number: {other:?}"),
        }
    }

    /// The chosen option of `name`, one of the spec's option names.
    pub fn choice(&self, name: &str) -> &'static str {
        match self.values.get(name) {
            Some(Resolved::Choice(v)) => v,
            other => panic!("parameter {name} is not a declared choice: {other:?}"),
        }
    }

    /// A count or number as `f64`, for the relation checks.
    fn scalar(&self, name: &str) -> f64 {
        match self.values.get(name) {
            Some(Resolved::Count(v)) => *v as f64,
            Some(Resolved::Number(v)) => *v,
            other => panic!("check on {name}, which is not a count or number: {other:?}"),
        }
    }

    /// The price of an indicator that declares [`ParamKind::Source`].
    pub fn source(&self) -> Source {
        match self.values.get("source") {
            Some(Resolved::Source(v)) => *v,
            other => panic!("source is not declared: {other:?}"),
        }
    }

    /// The price requested through `build_typed`'s generic source handling, if any.
    pub fn requested_source(&self) -> Option<Source> {
        self.requested_source
    }

    pub fn timestamp(&self, name: &str) -> Option<i64> {
        match self.values.get(name) {
            Some(Resolved::Timestamp(v)) => *v,
            other => panic!("parameter {name} is not a declared timestamp: {other:?}"),
        }
    }
}

/// Which registry entry point the values came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    F64Map,
    Typed,
}

/// Resolves `params` against `specs` and `checks`: unknown keys, then types and choices, then
/// ranges, then relations.
fn resolve(
    specs: &[ParamSpec],
    checks: &[Check],
    requested: &str,
    params: &TypedParams,
    input: Input,
    requested_source: Option<Source>,
) -> Result<ResolvedParams, RegistryError> {
    reject_unknown_keys(specs, requested, params.keys(), input == Input::Typed)?;

    // Pass 1: types and choices.
    let mut values = HashMap::new();
    let mut numbers: Vec<Queued> = Vec::new();
    for spec in specs {
        let given = params.get(spec.name);
        let alias = spec
            .legacy_alias
            .and_then(|a| params.get(a).map(|value| (a, value)));
        if let (ParamKind::Count { .. } | ParamKind::Number { .. }, Some((alias, value))) =
            (spec.kind, alias)
        {
            let alias_value = scalar(alias, value)?;
            numbers.push(match given {
                None => Queued::new(spec, alias, alias_value),
                Some(given) => {
                    let value = scalar(spec.name, given)?;
                    let mut queued = Queued::new(spec, spec.name, value);
                    if value != alias_value {
                        queued.conflict = Some((alias, alias_value));
                    }
                    queued
                }
            });
            continue;
        }
        let resolved = match (spec.kind, given) {
            (ParamKind::Count { default, .. }, None) => Resolved::Count(default),
            (ParamKind::Number { default, .. }, None) => Resolved::Number(default),
            (ParamKind::Choice { default, .. }, None) => Resolved::Choice(default),
            (ParamKind::Timestamp, None) => Resolved::Timestamp(None),
            (ParamKind::Source { default }, None) => Resolved::Source(default),
            (ParamKind::Source { .. }, Some(ParamValue::Source(source))) => {
                Resolved::Source(*source)
            }
            (ParamKind::Source { .. }, Some(other)) => return Err(unsupported(spec.name, other)),
            (ParamKind::Count { .. } | ParamKind::Number { .. }, Some(value)) => {
                numbers.push(Queued::new(spec, spec.name, scalar(spec.name, value)?));
                continue;
            }
            (ParamKind::Choice { options, .. }, Some(value)) => match (input, value) {
                (Input::F64Map, value) => {
                    let code = scalar(spec.name, value)?;
                    let last = options.len() - 1;
                    if !code.is_finite() || code.fract() != 0.0 || code < 0.0 || code > last as f64
                    {
                        return Err(whole_number_error(spec.name, code, 0, last));
                    }
                    Resolved::Choice(options[code as usize])
                }
                (Input::Typed, ParamValue::Enum(name)) => {
                    let name = name.to_lowercase();
                    match options.iter().find(|o| **o == name) {
                        Some(option) => Resolved::Choice(option),
                        None => {
                            return Err(RegistryError::InvalidEnumValue {
                                parameter: spec.name.to_string(),
                                value: name,
                                reason: format!("expected one of {}", options.join("|")),
                            })
                        }
                    }
                }
                (Input::Typed, other) => return Err(unsupported(spec.name, other)),
            },
            (ParamKind::Timestamp, Some(ParamValue::Timestamp(ts))) => {
                Resolved::Timestamp(Some(*ts))
            }
            (ParamKind::Timestamp, Some(other)) => return Err(unsupported(spec.name, other)),
        };
        values.insert(spec.name, resolved);
    }

    // Pass 2: ranges.
    for Queued {
        spec,
        given_as,
        value,
        conflict,
    } in numbers
    {
        if let Some((alias, alias_value)) = conflict {
            return Err(RegistryError::InvalidParameter {
                parameter: spec.name.to_string(),
                value,
                reason: format!(
                    "conflicting values for '{}' ({value}) and legacy alias '{alias}' \
                     ({alias_value}); set only one",
                    spec.name
                ),
            });
        }
        let resolved = match spec.kind {
            ParamKind::Count { min, max, .. } => {
                if !value.is_finite()
                    || value.fract() != 0.0
                    || value < min as f64
                    || value > max as f64
                {
                    return Err(whole_number_error(given_as, value, min, max));
                }
                Resolved::Count(value as usize)
            }
            ParamKind::Number { min, max, .. } => {
                let (min, max) = spec
                    .range_by
                    .and_then(|by| {
                        let chosen = match values.get(by.choice) {
                            Some(Resolved::Choice(option)) => *option,
                            other => {
                                panic!("range_by names {}, not a choice: {other:?}", by.choice)
                            }
                        };
                        by.ranges
                            .iter()
                            .find(|(option, _, _)| *option == chosen)
                            .map(|(_, min, max)| (*min, *max))
                    })
                    .unwrap_or((min, max));
                if !value.is_finite() || value < min || value > max {
                    return Err(RegistryError::InvalidParameter {
                        parameter: given_as.to_string(),
                        value,
                        reason: format!(
                            "Value must be a finite number between {} and {}",
                            min, max
                        ),
                    });
                }
                Resolved::Number(value)
            }
            ParamKind::Choice { .. } | ParamKind::Timestamp | ParamKind::Source { .. } => {
                unreachable!("only numbers queued")
            }
        };
        values.insert(spec.name, resolved);
    }

    // Pass 3: relations.
    let resolved = ResolvedParams {
        values,
        requested_source,
    };
    for check in checks {
        match *check {
            Check::Less { lower, upper } => {
                let (low, high) = (resolved.scalar(lower), resolved.scalar(upper));
                if low >= high {
                    return Err(RegistryError::InvalidParameter {
                        parameter: lower.to_string(),
                        value: low,
                        reason: format!("{lower} must be smaller than {upper}"),
                    });
                }
            }
            Check::AtMost {
                value,
                times,
                limit,
            } => {
                let (given, bound) = (resolved.scalar(value), resolved.scalar(limit));
                if times as f64 * given > bound {
                    return Err(RegistryError::InvalidParameter {
                        parameter: value.to_string(),
                        value: given,
                        reason: format!("{times} times {value} must not exceed {limit}"),
                    });
                }
            }
        }
    }
    Ok(resolved)
}

/// A numeric value waiting for its range check, with the name it was given under.
struct Queued<'a> {
    spec: &'a ParamSpec,
    given_as: &'static str,
    value: f64,
    /// The legacy alias given beside it with a different value.
    conflict: Option<(&'static str, f64)>,
}

impl<'a> Queued<'a> {
    fn new(spec: &'a ParamSpec, given_as: &'static str, value: f64) -> Self {
        Self {
            spec,
            given_as,
            value,
            conflict: None,
        }
    }
}

/// The scalar form of a numeric parameter; values without one (enum, text …) are a type error,
/// and an integer `f64` cannot hold exactly is an invalid value rather than a silently rounded one.
fn scalar(name: &str, value: &ParamValue) -> Result<f64, RegistryError> {
    match (value.as_f64(), value) {
        (Some(v), _) => Ok(v),
        (None, ParamValue::Int(v) | ParamValue::Timestamp(v)) => {
            Err(RegistryError::InvalidParameter {
                parameter: name.to_string(),
                value: *v as f64,
                reason: format!("integer {v} is not exactly representable as f64 (beyond ±2^53)"),
            })
        }
        (None, other) => Err(unsupported(name, other)),
    }
}

fn unsupported(name: &str, value: &ParamValue) -> RegistryError {
    RegistryError::UnsupportedParameterType {
        parameter: name.to_string(),
        type_name: value.type_name().to_string(),
    }
}

fn whole_number_error(name: &str, value: f64, min: usize, max: usize) -> RegistryError {
    RegistryError::InvalidParameter {
        parameter: name.to_string(),
        value,
        reason: format!(
            "Value must be a whole, finite number between {} and {}",
            min, max
        ),
    }
}

mod composites_a;
mod composites_b;
mod moving_averages;
mod oscillators;
mod structure;
mod volatility;
mod volume;

/// Every indicator, one list per family; the registry routes all builds through these. Each
/// definition lives beside its implementation.
const FAMILIES: &[(&str, &[&IndicatorDefinition])] = &[
    (
        "Moving averages, bands and trend lines",
        moving_averages::DEFINITIONS,
    ),
    ("Oscillators", oscillators::DEFINITIONS),
    ("Volatility and trend strength", volatility::DEFINITIONS),
    ("Volume", volume::DEFINITIONS),
    ("Market structure and patterns", structure::DEFINITIONS),
    ("Composite read-outs, part 1", composites_a::DEFINITIONS),
    ("Composite read-outs, part 2", composites_b::DEFINITIONS),
];

/// The indicators grouped by family, each with its label, for documentation and pickers. Every
/// catalog indicator appears exactly once.
pub fn families() -> impl Iterator<Item = (&'static str, &'static [&'static IndicatorDefinition])> {
    FAMILIES.iter().copied()
}

/// Every indicator definition.
pub fn definitions() -> impl Iterator<Item = &'static IndicatorDefinition> {
    FAMILIES
        .iter()
        .flat_map(|(_, family)| family.iter().copied())
}

/// A public calculation that is a module API without a per-bar catalog entry (the rule checks of
/// `elliott` read a list of swing nodes, not a stream of bars), with the facts the by-name lookups
/// answer for it. Only what is true of the calculation is declared; there is no build.
pub struct ModuleApiDefinition {
    pub name: &'static str,
    pub facts: IndicatorFacts,
}

const MODULE_APIS: &[&ModuleApiDefinition] = &[&crate::indicator::elliott::ELLIOTT_API];

/// Every module-API definition.
pub fn module_api_definitions() -> impl Iterator<Item = &'static ModuleApiDefinition> {
    MODULE_APIS.iter().copied()
}

/// The definition of `name` (canonical name or alias, case-insensitive), if it has one yet.
pub fn definition(name: &str) -> Option<&'static IndicatorDefinition> {
    let lower = name.to_lowercase();
    definitions().find(|d| d.name == lower || d.aliases.contains(&lower.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indicator::registry::{build_checked, build_typed, canonical_name, catalog};
    use crate::indicator::settle::REFERENCE_SHAPES;

    /// Debug strings throughout: they compare bit for bit, NaN included (in values and errors).
    fn fingerprint(
        result: Result<Box<dyn Indicator>, RegistryError>,
    ) -> Result<Vec<String>, String> {
        let mut indicator = result.map_err(|e| format!("{e:?}"))?;
        let mut out = vec![
            indicator.name().to_string(),
            indicator.warmup_period().to_string(),
        ];
        for bar in REFERENCE_SHAPES[0].series(900).iter().take(400) {
            let output = indicator.on_bar(bar).map(|o| {
                // `extra` sorted: a HashMap's Debug order differs between instances.
                let extra: std::collections::BTreeMap<_, _> = o
                    .extra
                    .iter()
                    .map(|(k, v)| (k.clone(), format!("{v:?}")))
                    .collect();
                format!(
                    "{:?} {:?} {:?} {extra:?} {:?} {:?} {:?}",
                    o.value, o.secondary, o.signal, o.state, o.reason, o.artifacts
                )
            });
            out.push(format!("{output:?}"));
            out.push(format!("{:?}", indicator.alerts()));
        }
        Ok(out)
    }

    /// Every definition is in the catalog under its name, every alias resolves to it, and both
    /// entry points build it with its defaults. (Until step 4 of plan 49 a difference test
    /// compared each definition with the registry's former `match`, over hundreds of valid and
    /// invalid parameter combinations; it passed for all 130 before the `match` was removed.)
    #[test]
    fn every_definition_is_reachable_by_name_and_alias() {
        let catalog = catalog();
        for definition in definitions() {
            assert!(
                catalog.iter().any(|e| e.name == definition.name),
                "{}",
                definition.name
            );
            for name in std::iter::once(definition.name).chain(definition.aliases.iter().copied()) {
                assert_eq!(canonical_name(name), definition.name);
                assert!(build_checked(name, &HashMap::new()).is_ok(), "{name}");
                assert!(build_typed(name, &TypedParams::new()).is_ok(), "{name}");
            }
        }
    }

    const PAIR: IndicatorDefinition = IndicatorDefinition {
        name: "pair",
        aliases: &[],
        description: "test definition",
        params: &[
            ParamSpec::count("fast", 3, 1, 100).legacy_alias("quick"),
            ParamSpec::count("slow", 9, 1, 100),
        ],
        checks: &[Check::Less {
            lower: "fast",
            upper: "slow",
        }],
        facts: IndicatorFacts::price(),
        verification: Verification::Verified,
        build: |p| {
            Ok(Box::new(crate::indicator::moving_averages::SmaEngine::new(
                p.count("slow") - p.count("fast"),
            )))
        },
    };

    fn pair(params: &[(&str, f64)]) -> Result<usize, RegistryError> {
        let params = params.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        PAIR.build_from_f64("pair", &params)
            .map(|i| i.warmup_period())
    }

    #[test]
    fn legacy_alias_and_relation_match_the_registry_helpers() {
        assert_eq!(pair(&[("quick", 4.0)]), Ok(5));
        assert_eq!(pair(&[("fast", 4.0), ("quick", 4.0)]), Ok(5));
        // Same wording as `registry::get_usize_p_aliased` and `ensure_less`.
        assert_eq!(
            pair(&[("fast", 4.0), ("quick", 5.0)]),
            Err(RegistryError::InvalidParameter {
                parameter: "fast".into(),
                value: 4.0,
                reason: "conflicting values for 'fast' (4) and legacy alias 'quick' (5); set \
                         only one"
                    .into(),
            })
        );
        assert!(matches!(
            pair(&[("quick", 0.0)]),
            Err(RegistryError::InvalidParameter { parameter, .. }) if parameter == "quick"
        ));
        assert_eq!(
            pair(&[("fast", 9.0)]),
            Err(RegistryError::InvalidParameter {
                parameter: "fast".into(),
                value: 9.0,
                reason: "fast must be smaller than slow".into(),
            })
        );
        assert!(matches!(
            pair(&[("old", 1.0)]),
            Err(RegistryError::UnknownParameter { parameter, .. }) if parameter == "old"
        ));
    }

    /// The unified `zigzag_advanced`: the same deviation through either entry point and either
    /// name, and mode-dependent ranges.
    #[test]
    fn zigzag_advanced_takes_the_same_parameters_on_both_entry_points() {
        use crate::indicator::zigzag_advanced::{AdvancedZigZagEngine, ZigZagDeviationMode};
        let f64_build = |params: &[(&str, f64)]| {
            let params: HashMap<String, f64> =
                params.iter().map(|(k, v)| (k.to_string(), *v)).collect();
            fingerprint(build_checked("zigzag_advanced", &params))
        };
        let typed_build = |params: Vec<(&str, ParamValue)>| {
            let params: TypedParams = params
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect();
            fingerprint(build_typed("zigzag_advanced", &params))
        };
        let atr_mode = || ("deviation_mode", ParamValue::Enum("atr_multiple".into()));
        let reference = fingerprint(Ok(Box::new(AdvancedZigZagEngine::new(
            3,
            2,
            ZigZagDeviationMode::AtrMultiple(2.5),
            14,
        ))));
        assert_eq!(
            typed_build(vec![
                atr_mode(),
                ("deviation_value", ParamValue::Float(2.5))
            ]),
            reference
        );
        assert_eq!(
            typed_build(vec![atr_mode(), ("deviation_pct", ParamValue::Float(2.5))]),
            reference
        );
        assert_eq!(
            f64_build(&[("deviation_mode", 1.0), ("deviation_pct", 2.5)]),
            reference
        );
        assert_eq!(
            f64_build(&[("deviation_mode", 1.0), ("deviation_value", 2.5)]),
            reference
        );

        // Percent: up to 100; ATR multiples: up to 1000.
        let percent_error = f64_build(&[("deviation_pct", 500.0)]).unwrap_err();
        assert!(
            percent_error.contains("between 0.001 and 100"),
            "{percent_error}"
        );
        assert!(f64_build(&[("deviation_mode", 1.0), ("deviation_pct", 500.0)]).is_ok());
        assert!(f64_build(&[("deviation_mode", 2.0)]).is_err());

        // The typed path reads deviation_pct like the f64 path.
        assert_eq!(
            typed_build(vec![("deviation_pct", ParamValue::Float(5.0))]),
            f64_build(&[("deviation_pct", 5.0)])
        );
    }

    #[test]
    fn resolve_reports_types_before_ranges() {
        let atr = &crate::indicator::atr::ATR_DEFINITION;
        let params: TypedParams = HashMap::from([
            ("atr_len".to_string(), ParamValue::Float(0.0)),
            ("sig_len".to_string(), ParamValue::Enum("x".into())),
        ]);
        assert!(matches!(
            atr.build_from_typed("atr", &params, None),
            Err(RegistryError::UnsupportedParameterType { parameter, .. }) if parameter == "sig_len"
        ));
    }
}
