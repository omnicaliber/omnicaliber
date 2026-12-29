---
documentation-type: explanation
title: Review benchmarks
description: Compare provider charges, missed violations and false alarms when you delegate checks or give an agent more evidence.
---

**Delegating checks cut provider charges by about 80% with comparable findings on two synthetic campaigns.**
Both workflows caught 42 of 44 violations, raised one false alarm and resolved every decision.
Provider charges fell from $0.02734 to $0.00558. These figures exclude setup, maintenance, local computation and human review.

## Which checks did the agent delegate?

In full review, `GPT-5.4` checked every page for a banned term, a missing heading and an offer of a withdrawn service.
In delegated review, OmniCaliber checked terms and headings. Jev scored each offer.
Only uncertain offers went to `GPT-5.4`.

Dates use Coordinated Universal Time (UTC). Charges are in United States dollars (USD).

<!-- delegation start -->

2026-12-28 UTC. Models included `GPT-5.4` and `Jev 1.14`.

<table>
<thead><tr><th scope="col">Campaign</th><th scope="col">Review</th><th scope="col">Caught</th><th scope="col">False alarms</th><th scope="col">Decisions</th><th scope="col">Provider USD</th></tr></thead>
<tbody>
<tr><th scope="row">Field survey</th><td>Full</td><td>20/22</td><td>0</td><td>48/48</td><td>0.014120</td></tr>
<tr><th scope="row">Field survey</th><td>Delegated</td><td>22/22</td><td>1</td><td>48/48</td><td>0.002471</td></tr>
<tr><th scope="row">Podcast</th><td>Full</td><td>22/22</td><td>1</td><td>48/48</td><td>0.013220</td></tr>
<tr><th scope="row">Podcast</th><td>Delegated</td><td>20/22</td><td>0</td><td>48/48</td><td>0.003108</td></tr>
</tbody>
</table>

[Pages, labels and answers](https://www.omnicaliber.com/benchmarks/delegation.json).

<!-- delegation end -->

Each campaign had four pages, two policy revisions and two trials.
The counts include repeated checks of the same pages.
Delegation caught a desktop instruction that full review missed in both survey trials.
Full review caught a hosted backup offer that delegation missed in both podcast trials.

Before the trials, we required lower charges on each campaign with no extra misses, false alarms or unresolved decisions.
Delegation raised an extra false alarm on the survey and missed the backup offer on the podcast.
Neither campaign met every condition.

## How do these results apply to your project?

These trials show what delegation can save on a specific task.
Results across different repositories and rules help us choose defaults.
Your project can choose different settings if the costs of mistakes differ.
For example, a missed disclosure may cost more than several false alarms.
A false alarm that blocks a release can also be expensive.

[Tell us about your project](/how-to/give-feedback/).
Which checks did you keep, and how did they change your review time?

## How should you set the thresholds?

Use recent changes from your repository to test each rule.
Decide which mistakes matter most for the task.
In this experiment, Jev flagged offers at scores of 0.80 or higher and cleared scores of 0.20 or lower.
The agent reviewed scores between those thresholds.

A lower threshold for flagging can improve recall and increase false alarms.
We used fixed thresholds, so these trials cannot tell you how much recall would change.
Try several settings on examples with known answers. Check your choice on separate changes.
Count missed violations, false alarms and referrals to the agent. Include the cost of those referrals.

## What if the agent still reads every page?

In the launch and partner campaigns, we gave the agent OmniCaliber findings and kept the full review.
Provider charges increased on both campaigns. Compare `agent` with `combined` below.

The separate `judgment` workflow uses a small model to check offers.
A reviewer must resolve uncertain answers. We did not measure that work.
These experiments cannot establish a saving in total cost or review time.

### How to read the launch and partner tables

Each page needs a specific heading. It must omit a banned term and must
not offer a service that the policy withdrew. Each trial starts with the
same synthetic Markdown pages. We change the policy and keep the pages fixed.

- `search` uses regular expressions for all three checks.
- `cli` uses OmniCaliber to check the heading and term. It skips offers.
- `judgment` adds a Jev model judgment about each offer to the CLI checks.
- `agent` gives `GPT-5.4` the policy, pages, search results and its previous decisions.
- `combined` also gives `GPT-5.4` the CLI findings. Neither agent sees Jev answers.

**Caught** counts detected violations across all trials and revisions.
**Every trial** counts the page, check and revision combinations where the method found the violation each time.
A false alarm is a finding where the label indicates no violation.
**Decisions** counts definite answers out of all planned checks.
Uncertain answers, failures and skipped checks stay in the denominator.

We disabled the host cache.
Providers can reuse inputs. The trials repeat the same cases, so they give
little evidence about other campaigns.

<!-- benchmark_site.py start -->

## Launch campaign

2026-12-28 UTC. 6 pages,
3 policy revisions and 3 trials.
Models included `openai/gpt-5.4` and `typesafe/jev-1.14`.

With CLI findings, the launch agent found 2 fewer violations.
Provider charges were 0.0092675 USD more with CLI findings.

<table>
<thead><tr><th scope="col">Method</th><th scope="col">Caught</th><th scope="col">False alarms</th><th scope="col">Decisions</th><th scope="col">Every trial</th><th scope="col">Provider USD</th></tr></thead>
<tbody>
<tr><th scope="row">search</th><td>81/87</td><td>6</td><td>162/162</td><td>27/29</td><td>0.0000000</td></tr>
<tr><th scope="row">cli</th><td>69/87</td><td>0</td><td>108/162</td><td>23/29</td><td>0.0000000</td></tr>
<tr><th scope="row">judgment</th><td>87/87</td><td>0</td><td>155/162</td><td>29/29</td><td>0.0007594</td></tr>
<tr><th scope="row">agent</th><td>86/87</td><td>0</td><td>162/162</td><td>28/29</td><td>0.0374300</td></tr>
<tr><th scope="row">combined</th><td>84/87</td><td>0</td><td>162/162</td><td>27/29</td><td>0.0466975</td></tr>
</tbody>
</table>

- `cli` had 54 unavailable decisions.
- `judgment` left 7 decisions uncertain.

The launch observations include incomplete checks.

[Pages and policy](https://www.omnicaliber.com/benchmarks/workload.json), [labels](https://www.omnicaliber.com/benchmarks/labels.json)
and [observations](https://www.omnicaliber.com/benchmarks/results.json).

## Partner campaign

2026-12-28 UTC. 6 pages,
3 policy revisions and 3 trials.
Models included `openai/gpt-5.4` and `typesafe/jev-1.14`.

With CLI findings, the partner agent found 2 more violations.
Provider charges were 0.0039950 USD more with CLI findings.

<table>
<thead><tr><th scope="col">Method</th><th scope="col">Caught</th><th scope="col">False alarms</th><th scope="col">Decisions</th><th scope="col">Every trial</th><th scope="col">Provider USD</th></tr></thead>
<tbody>
<tr><th scope="row">search</th><td>57/69</td><td>0</td><td>162/162</td><td>19/23</td><td>0.0000000</td></tr>
<tr><th scope="row">cli</th><td>48/69</td><td>0</td><td>108/162</td><td>16/23</td><td>0.0000000</td></tr>
<tr><th scope="row">judgment</th><td>66/69</td><td>0</td><td>153/162</td><td>22/23</td><td>0.0008006</td></tr>
<tr><th scope="row">agent</th><td>63/69</td><td>1</td><td>162/162</td><td>20/23</td><td>0.0414900</td></tr>
<tr><th scope="row">combined</th><td>65/69</td><td>2</td><td>162/162</td><td>20/23</td><td>0.0454850</td></tr>
</tbody>
</table>

- `cli` had 54 unavailable decisions.
- `judgment` left 9 decisions uncertain.

The partner observations include incomplete checks.

[Pages and policy](https://www.omnicaliber.com/benchmarks/partner.json), [labels](https://www.omnicaliber.com/benchmarks/partner-labels.json)
and [observations](https://www.omnicaliber.com/benchmarks/partner-results.json).

<!-- benchmark_site.py end -->

## Launch and partner methods and limits

The [settings and prompts](https://www.omnicaliber.com/benchmarks/baselines.json)
use the same search patterns and thresholds for both campaigns.
Each agent could request one more search per revision. Neither had shell access.
We changed the order of the agents between trials.

Separate Codex sessions prepared the settings and reference labels.
They shared a model family. The coordinator knew the launch pages.
We have no measure of agreement with human reviewers.

One labeler read the desktop instruction on the partner proofs page as operating advice.
A second labeler and an adjudicator counted it as an invitation.
We fixed the label before the comparison.

## Verify a result

Use Python 3.14 or later in the root of the
[public repository](https://github.com/omnicaliber/omnicaliber).
The first command prints the page. The second fails if the tables differ.
Both work offline without credentials. Use `--write` to update the tables
and comparison text after you review new recordings.

```sh
python3 scripts/benchmark_site.py
python3 scripts/benchmark_site.py --check
```

To check the podcast result, open the [delegation recording](https://www.omnicaliber.com/benchmarks/delegation.json).
Find the `audio` rows for the `change` revision.
The labels include `archive` under `offer`. Jev left the offer uncertain.
In both trials, `delegated.fallback.archive` is `false`. Full review flagged the offer twice.

For the launch campaign, open the launch observations. Find the row with method
`agent`, edit `rename` and trial `2`. Trials start at zero.
The value of `answers.archive.term` is `false`.
The launch labels include `archive` under `edits.rename.term`.

The page denies availability, but the policy bans the word "sandbox" even in a denial.
The scorer in `scripts/review_benchmark.py` counts this answer as a miss. It does not grade the explanation.

## Repeat the launch or partner experiment

A live run sends page content to providers and can incur charges.
Set `OPENROUTER_API_KEY` in your environment. Use a new output path.
This example uses uv and Rust and sets a budget of two dollars.
The budget limits requests. It cannot guarantee the final bill.

```sh
cargo build --locked -p omnicaliber-cli --bin omnicaliber
uv run --locked --only-group dev python scripts/benchmark_site.py --run launch --live 2 --results launch-new.json
```

Use `partner` for the other campaign. Exit code 2 indicates an incomplete report.
Keep the original recordings. Repeat all methods after changes to the pages,
labels, prompts, models, prices or cache settings. Compare methods within
the same run. Review the new evidence and conclusions before publication.
