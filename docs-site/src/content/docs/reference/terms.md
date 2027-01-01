---
documentation-type: reference
title: Terms
description: Technical terms used in this documentation.
---

A [rule](#rules-and-checks) states a requirement. A [finding](#results) identifies a possible problem.
[Terms in other tools](/explanation/terms-in-other-tools/)
compares these terms with the terms of other linters.

## Rules and checks

- **ruleset**: A set of selected rules and their settings.
- **rule**: A requirement that OmniCaliber can check. Each rule has an ID, for example `omnicaliber/no-em-dash`.
- **check**: One evaluation of one rule on one input. A rule is the definition, and a check is the use of that rule.
- **run**: One use of OmniCaliber on a set of inputs. A run can contain many checks.
- **configuration**: Settings that select rules and control their behavior.
- **required analysis**: The type of input data that a rule reads, for example `prose` or `pdf`.
- **deterministic check**: A check that uses only its input and specified logic. The same input always gives the same result.
- **lookup check**: A check that asks an external service for a fact, for example the status of a URL. It does not use a model.
- **model check**: A check that uses a model provider.
- **model provider**: A service or a local server that processes model requests. The configuration and some messages call it a decision provider.
- **decision model**: A model that gives scores or choices for specified questions. It does not write text.
- **verifier**: A service that compares a claim with evidence, for example from the web.

## Inputs

- **artifact**: An item that OmniCaliber checks, for example a document, an image, or a web page.
- **document snapshot**: The content of a document at one time. Source locations refer to this content.
- **view**: An analysis of an artifact that a rule can read, for example the pixels of an image.
- **derivation**: A named operation that makes a new artifact from its input, for example text from an image.
- **overlay**: A fixed set of concepts or relationships that OmniCaliber gets from snapshots. Rules read these records to check the content.
- **graph**: A set of nodes and edges. In a relationship graph, a node identifies an artifact or part of it. An edge identifies a relationship and its direction.
- **file-set rule**: A worker rule that gets facts from each file in one or more sets. It compares the facts once.
- **project inputs**: A file that lists the files and records of a project. Some rules use it to find the target of a reference.
- **inventory**: The list of possible targets that a check can use. An incomplete inventory cannot show that a target is missing.
- **source location**: The position of evidence in the original input.

## Results

- **finding**: A problem that a rule identifies. A finding can be incorrect.
- **evidence**: Source content that supports a finding or judgment.
- **severity**: The importance of a finding: `error`, `warning`, or `info`. Only `error` findings cause exit code 1.
- **confidence**: A score from a model for one finding. It is not the severity, and it does not prove that the finding is correct.
- **execution failure**: A problem that prevents a check from completing. It is not a finding, and it is not the `error` severity.
- **inconclusive**: The status of a check that has insufficient evidence for a conclusion.
- **skipped rule**: A selected rule that cannot check a type of file. OmniCaliber reports the skip, and the run can be complete.
- **coverage**: The record of selected checks and their status.
- **completion**: The status of a full run: `complete`, `planned`, or `partial`.
- **quality gate**: The decision that a run passes or fails. Findings and completion control this decision.
- **reporter**: A component that writes results in a format, for example JSON.
- **diagnostic**: A message that an editor shows for a finding. The Language Server Protocol uses this term.

## Changes to results

- **suppression**: A comment in the source that hides the findings of a rule for a specified part of the file.
- **baseline**: A file that records accepted findings. A subsequent run reports only findings that are not in the baseline.
- **accepted finding**: A finding that the baseline contains. Acceptance does not mean that the finding is incorrect.
- **exclusion**: A configuration pattern that removes files from a run. OmniCaliber does not check these files.
- **fix**: A change that can correct a finding. A fix is safe, unsafe, or for display only.

## Extension vocabulary

- **plugin**: A package of project rules or adapters. A manifest describes it.
- **worker**: The program that runs the rules or adapters of a plugin. It runs in a separate process that can check many documents.
- **manifest**: A file that identifies a plugin and its functions. A worker manifest gives the command to run. A WebAssembly manifest gives the component digest and resource limits.
- **sandbox**: An environment that limits the data and services a plugin can use.
- **export**: A plugin function that the host can select by name.
- **digest**: A value calculated from the contents of a file. The CLI uses SHA-256 to detect changes.
- **attestation**: A signed record that identifies the workflow that produced a release file.
- **adapter**: A worker that gets text or other data from a file format.
- **extractor**: A tool that produces one type of content from a different type, for example text from a PDF.
- **Plugin Communication Protocol**: The format of the messages between OmniCaliber and a worker.

## Software terms

The documentation also uses established software names. These include CLI, SDK,
MCP, LSP, JSON, JSON5, Markdown, Web Worker, and WebAssembly.

The pages give the meanings of abbreviations at their first use where the meaning is necessary
for the task. Product names and code identifiers keep their original spelling.
