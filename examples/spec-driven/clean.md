# Snapshot requirements

This synthetic example describes snapshot behavior informed by ADR-0002.
GitHub references belong to omnicaliber/omnicaliber.

## Current behavior

Requirement: REQ-001 | current | #84 | AC-001 :: When a source changes after parsing, the reader shall retain the original snapshot. End.

Acceptance: AC-001 :: Given a parsed file containing Café When the file is replaced Then the captured source still contains Café. End.

Requirement: REQ-002 | current | - | AC-002 :: If a finding splits a UTF-8 code point, then the host shall reject the finding. End.

Acceptance: AC-002 :: Given a finding inside the encoding of é When the host validates its span Then it reports an invalid boundary. End.

## Draft

Requirement: REQ-003 | draft | #84 | - :: The provider shall expose TBD semantic concepts. End.

## Someday

Requirement: REQ-004 | someday | - | - :: The provider may infer requirement groups. End.

## Quoted syntax example

```text
Requirement: REQ-999 | current | - | - :: TODO. End.
```
