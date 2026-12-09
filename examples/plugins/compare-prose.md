# Cross-format comparison workers

`compare_prose.py` compares a statement with a separately captured reference.
Use `compare-docx-pdf-policy.json` for a DOCX statement and PDF reference, or
`compare-audio-terms-policy.json` for a spoken promise and written terms.

Set each policy's executable paths and reference path for your machine. DOCX
requires Xberg 1.5.5; PDF requires Poppler's `pdftotext`. The audio command uses
the [transcription contract](../../docs/requirements/audio.md#pluggable-transcription).
It must report confidence explicitly if the comparison is to proceed beyond
uncertainty. An absent confidence value remains unknown.

Run the worker through the host with a budget file:

```sh
omnicaliber plugins --config examples/plugins/compare-docx-pdf-policy.json \
  --budget /path/to/budget.json /path/to/statement.docx
omnicaliber plugins --config examples/plugins/compare-audio-terms-policy.json \
  --budget /path/to/budget.json /path/to/promise.wav
```

The host owns source capture, extraction, model calls, and evidence conversion.
The rule supplies comparison instructions and provisional probability thresholds.
A clear observed contradiction produces a finding; ambiguity produces an
inconclusive target. DOCX's unverified original coverage remains visible even
when the worker identifies a contradiction in extracted text.

`tests/worker_mapped.rs` checks native evidence and immutable captures with local
fake extractors. `python/tests/test_compare_prose.py` supplies fixed model answers
to exercise the worker protocol. These fixtures make no model-accuracy claim.
