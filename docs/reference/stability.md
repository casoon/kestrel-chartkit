---
title: Stability of the public API
description: Which public paths are promised, which are for advanced composition only, how breaking changes are released, and which enums can grow.
order: 5
---

kestrel-chartkit is pre-1.0. This page says which part of the public surface a consumer can build
on and what a breaking change looks like.

## Tiers

| Tier | Paths | Promise |
|---|---|---|
| **Stable** | Root re-exports (`kestrel_chartkit::…`), plus the modules in the first table below | Changes only in a minor version, listed under `Breaking` in the changelog; a renamed item is first kept as a `#[deprecated]` alias |
| **Composition** | The remaining public modules (second table) | Public for advanced use; signatures can change in a minor version without a deprecation period |
| **Internal** | Everything `pub(crate)` or private | No promise |

Modules in the stable tier, by area:

| Area | Modules |
|---|---|
| Data contracts | `model`, `timeframe`, `artifact`, `event`, `contract`, `session` |
| Analysis | `indicator`, `analytics`, `structure`, `regime`, `scoring`, `signal`, `applicability`, `transform`, `engine`, `stats`, `data_snooping` |
| Evaluation and simulation | `evaluation`, `synthetic`, `execution`, `risk`, `portfolio`, `stress` |
| Valuation | `valuation`, `option`, `finance` |
| Drawing | `viz` |

Composition tier: `adapters`, `changepoint`, `checkpoint`, `clustering`, `graph`, `heatmap`,
`intrabar`, `lifecycle`, `parity`, `point_and_figure`, `regime_advanced`, `runner`, `scenario`,
`series`, `telemetry`, `cross_asset`, and `calendar` (feature `calendar`).

The split follows use: the sibling repositories reach the stable modules; the others have no
outside user yet and stay free to change until one appears.

## Breaking changes

- Before 1.0 a breaking change raises the minor version and carries `!` in the commit subject.
- CI compares the public surface with the latest crates.io release (`cargo-semver-checks`) and fails
  on a breaking change that has no version bump behind it.
- The minimum supported Rust version is `rust-version` in `Cargo.toml`; CI builds with exactly
  that toolchain.

## Enums that can grow

The error enums (`RegistryError`, `GraphError`, `BarValidationError`, `FinanceError`, `OptionError`,
`PortfolioError`, `StressError`, `SessionConfigError`, `LifecycleError`, `ContractSpecError`,
`FxConversionError`, `ValuationError`, `ValuationContextError`, `InstrumentMetaError`,
`VolumeProfileConfigError`, `RecordSetupError`, `SplitError`), `ApplicabilityReason` and `Artifact`
are `#[non_exhaustive]`: a `match` needs a wildcard arm, and a new variant is not a breaking change.

Enums that describe a closed vocabulary (`EventPhase`, `OrderSide`, `ParamKind`, `OutputRange`, …)
stay exhaustive on purpose, so adding a variant is a breaking change that the compiler points out.
Result structs with public fields are not `#[non_exhaustive]` either: consumers build some of them
with a struct literal, and a new field is announced as a breaking change.
