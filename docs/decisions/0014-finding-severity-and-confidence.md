---
status: accepted
date: 2026-12-02
visibility: public
---

# 0014: Model severity and confidence as separate finding axes

## Context

Findings had no severity: the CLI reported a binary pass/fail and any finding
failed the run. The brief and the
severity survey call for
configurable severity, and the [ubiquitous language](../../UBIQUITOUS_LANGUAGE.md)
already reserved `Severity`, `Confidence`, `Relevance`, and `Disposition` as
separate attributes with the levels unselected.

Severity touches several components at once (the finding data model, rule
authoring, configuration resolution, the reporter, the quality gate, and the
Plugin Communication Protocol bindings), and the choice is costly to reverse once
findings and
baselines carry it. The product is also model-driven: decision models return a
probability, which invites the mistake of treating low confidence as low
severity. The survey documents that conflation as a long-standing error the
literature spent effort separating (Ruthruff et al.; Kremenek and Engler's
z-ranking). A durable record is warranted.

## Options

1. **One ordered scale that folds in certainty** (a single "how bad / how sure"
   number). Simplest to display, but destroys the distinction between a correct
   finding at low severity and an uncertain one, and makes gating depend on model
   calibration.
2. **Severity as rule-fixed, not configurable.** Matches PMD/Vale's rule-declared
   level, but prevents a team from demoting a noisy rule, the reason ESLint,
   RuboCop, and Checkstyle made severity configurable.
3. **Separate orthogonal axes: a configurable severity (rule default + override)
   and a per-finding confidence the check produces**, with the quality gate taking
   both as inputs. More fields, but matches SpotBugs (category/rank/confidence as
   three fields) and SARIF (`kind`/`level`/`rank` kept apart).

## Decision

Adopt option 3.

- **Severity** is a small, closed, ordered, SARIF-aligned set: `error`,
  `warning`, `info`. A rule declares a default
  (`BuiltinRule::default_severity`); effective configuration overrides it per
  rule and per path scope (`RuleConfig.severity`, `RuleOverride.severity`).
  Severity is policy, not a fact about the artifact.
- **Confidence** is an `Option<f64>` on the finding, produced by the check: the
  raw model probability for single-judgment model checks, and `None` for
  deterministic and aggregate checks that carry no single calibrated
  probability. It is never derived from severity, nor severity from it.
- **The gate is a separate decision** that takes both axes as inputs. Only
  `error`-severity findings that pass their rule's confidence threshold fail the
  run; warning and info are reported but non-blocking. A per-rule
  `confidence_threshold` (default on the visual rules, overridable) classifies a
  model finding below it as low-confidence: hidden unless requested and never
  gating. This generalizes the former hard-coded `0.8` visual cutoff.

Category (correctness/smell/style) is deliberately deferred; the survey flags it
as the axis whose cross-artifact meaning is unproven and warns against
over-engineering the taxonomy before evidence.

## Consequences

- The default-enabled `no-em-dash` rule defaults to `warning`, so a fresh run now
  reports em dashes and exits 0; gating is opt-in by raising a rule to `error`
  (this repository does so in its own `omnicaliber.json`). This is a behavior
  change from the previous "any finding fails."
- Severity is resolved at the policy layer (`ScopedConfig::finding_policy` →
  `FindingPolicy` in finding management), not stamped during detection, keeping
  rule code free of configuration. Uncatalogued rule ids (the reference checker's
  `references-exist`) resolve to `error` so an unknown finding still blocks.
- The text reporter prints severity and any confidence; see the
  [CLI spec](../requirements/cli.md). The [rules spec](../requirements/rules.md)
  and [finding-management spec](../requirements/finding-management.md) carry the
  axis definitions and the gate predicate.
- The Plugin Communication Protocol wire `Finding`/`Diagnostic` and SARIF export do not
  yet
  carry severity; those, a numeric `rank`, per-quality severities, and the
  category axis are tracked as follow-ups in the
  survey.
  A rule authored through a worker still resolves to the `error` fallback until
  the protocol carries a declared default.
- `ubiquitous-language-jev` keeps its own glossary-policy threshold and
  `unslop-jev` its per-detector thresholds; the central `confidence_threshold`
  applies only to rules that declare one, to avoid two mechanisms gating the same
  finding.
