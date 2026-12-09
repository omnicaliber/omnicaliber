# ADR-0002: Retain immutable source snapshots

Status: Accepted for this synthetic example.

A file can change after parsing. Keep the parsed bytes in an immutable snapshot
so findings retain their original evidence. Reading the file again when rendering
a finding could attach its location to different content.

This fixture illustrates the repository's decision naming convention. The
project's actual decision is
[ADR-0002](../../../../../docs/decisions/0002-source-snapshots.md).
