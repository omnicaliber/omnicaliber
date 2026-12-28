---
visibility: public
---

# Audio metadata and transcripts

## Metadata inspection

The Rust `audio::Ffprobe` host shall inspect a local file with ffprobe JSON output.
It shall resolve the file to an absolute path before invocation and invoke the
executable directly without a shell. Missing files, directories, missing
executables, failed processes, malformed output, and inputs without audio streams
shall produce errors.

`artifacts::audio::Metadata::from_ffprobe_json` shall parse container properties
and audio streams independently of process I/O. It shall preserve original stream
indexes and tag spelling, keeping container and stream tags separate. It shall
ignore non-audio streams and unknown ffprobe fields. Absent optional properties
shall remain absent. Duration, bitrate, and sample rate shall retain ffprobe's
string representation; rules must handle unknown values explicitly.

Inspection reads metadata; it does not certify that the entire recording decodes.

## Pluggable transcription

`audio::TranscriptProvider` shall accept a local file path and an optional
language and return a validated audio `Document`. Hosts shall retain the original
audio snapshot. The command provider captures the bytes and gives the executable
a temporary copy. Mutation or deletion of the original cannot change transcription
evidence. The host rejects a provider that changes its temporary input.

`CommandTranscriptProvider` shall invoke a selected executable directly with
`--input ABSOLUTE_PATH` and, when supplied, `--language LANGUAGE`. It shall parse
stdout as a JSON `Transcription` with optional
[step metadata](cli.md#command-cache-keys-and-output-metadata). Logs belong on stderr. Failed processes, invalid
UTF-8, malformed JSON, and invalid evidence shall produce errors. The command
owns model dependencies and may use local inference or a hosted service.

The response shall contain a finite, nonnegative duration in seconds, a nonblank
provider description, an optional language, and a list of cues. Each cue shall
contain nonblank text, finite start and end times in seconds, and an optional
speaker identifier. Start times shall be nonnegative and nondecreasing. End times
shall exceed start times and shall not exceed the recording duration. Overlapping
cues shall be allowed for simultaneous speakers. Empty cue lists shall be valid.
A cue may declare a finite `confidence` between zero and one; omission means unknown.
The response may declare `complete` and `omissions`. An omission has finite `start`
and `end` times within the duration and a nonblank `reason`. Unknown coverage,
omissions, empty cues, and process diagnostics cannot authorize absence claims.
Successful-process diagnostics remain available through `Document::warnings`.
Unknown fields in transcription responses and cues shall be rejected.

Example response:

```json
{
  "duration": 60.0,
  "provider": "local-whisper/model-version",
  "language": "en",
  "cues": [
    {"text": "you", "start": 42.0, "end": 42.5, "speaker": null},
    {"text": "guys", "start": 43.0, "end": 43.5, "speaker": null}
  ]
}
```

Providers shall report times on the original recording timeline after undoing
trimming or other preprocessing. A cue may represent a word or a whole segment;
providers shall retain their actual timing precision. The core does not infer
word timing, confidence, or speakers. A Whisper wrapper must normalize its native
output to this contract; a model installation is not included.

## Process deadlines

`Ffprobe` shall default to a 30-second deadline. `CommandTranscriptProvider`
shall default to 600 seconds. Each Rust adapter shall accept a `Duration` through
`with_timeout`; zero shall expire immediately. Both shall use the shared
[lifecycle contract](images.md#process-deadlines), including cancellation of pipe
I/O, termination and reaping of the direct child, and captured timeout diagnostics.
Audio commands shall receive closed stdin.

The example shall expose `--ffprobe-timeout-seconds` and
`--transcript-timeout-seconds`, with the same defaults and a range of 1 through
86400 whole seconds. Inspection and transcription shall run independently.
Completed findings shall print even if the other adapter fails; any execution
failure shall produce exit code 2.

## Prose and evidence

The immutable transcript shall join cue text with spaces and implement
`TextSource` and `ProseArtifact`. Source offsets shall be UTF-8 byte offsets in the
transcript. Each cue shall preserve its text verbatim. Synthetic spaces shall
carry no audio evidence. Evidence lookup shall return whole intersecting cues,
including for partial-word matches, and reject empty, invalid, or split-UTF-8
ranges by returning no evidence.

All transcript text shall participate in prose analysis. Text resembling
suppression comments shall remain ordinary speech. Punctuation checks evaluate
the transcript provider's punctuation choices. Recognition errors can affect
language findings; timestamps let a reviewer check the recording.

## Rust example

[The runnable example](../../examples/audio-lint.rs) checks for a nonblank
container title, checks every audio stream for a sample rate of 44100 or 48000 Hz,
and optionally checks the case-sensitive phrase `you guys` in transcript prose.
Its title lookup ignores ASCII case. It reports all cue intervals supporting a
phrase match. These thresholds and wording choices are sample policies.

```sh
cargo run --example audio-lint -- recording.wav
cargo run --example audio-lint -- recording.wav \
  --transcript-command /path/to/whisper-wrapper --language en
```

The example requires ffprobe on PATH. It exits 0 for no findings, 1 for findings,
and 2 for inspection or transcription errors. Metadata-only invocation shall not
run a transcript provider.

## Audio in `check`

The CLI shall infer `.wav`, `.mp3`, `.m4a`, `.flac`, and `.ogg`
case-insensitively, accept `--format audio` including binary stdin, and
include audio in directory discovery. `check`, MCP lint, and the Python and
JavaScript `check_file` bindings read audio through
`execution::views::lint_file`. `--fix` and the LSP server accept only text
inputs.

Prose rules shall run over the transcript from the configured
`audio-transcript` [extractor](cli.md#extractor-configuration). It has no
default backend, so without an entry each audio prose rule fails as
unavailable and the message names the route. The
[MCP server](mcp.md#executables-named-by-configuration) and the
[bindings](bindings.md#programs-named-by-configuration) shall run it only after
an opt-in. Findings carry `Audio` cue
locations and `derivations: ["audio-transcript"]`. Cancellation shall stop the
provider process and fail the route's rules. The output bound is the
configured `output_limit_mib`, or 64 MiB.

Native `check` and `--watch` shall use the [local view cache](prose.md#persistent-view-reuse)
for built-in rules and workers that request mapped audio prose. Store the
provider response only after validation and only for declared complete
coverage with at least one cue, no omissions and no diagnostics. Report gaps
and failures on the current run and retry on the next request. On a hit,
enforce the caller's output bound, validate the response against the current
audio snapshot and run the current rules over the original cue text and times.

The key includes the recording bytes, language, backend, command, resolved
executable path and contents, timeout and configured output limit. A wrapper
that switches models should use `cache_key: "provider"` and identify the
active revision. Without a provider key, change `--cache-namespace` or
clear `views` under `--cache-dir` before checking with the new model.
Restrict access to cached transcripts to readers of the recordings.

`Document::gaps` shall list what every host reports beside those findings,
and the plugin host and `lint_file` shall both use it. A transcript without
declared complete coverage carries an inconclusive `coverage` outcome, and an
inconclusive `content` outcome when it has no cues. Each declared omission is
an inconclusive `omission-N` outcome, and each retained provider diagnostic a
failed `diagnostic-N` outcome. An outcome leaves its rule incomplete and the
run partial. A transcript declared complete, with no omissions or diagnostics,
can gate clean. A provider that writes progress to stderr therefore never
gates clean; providers should keep stderr for problems.

## Evidence

[Pure audio representation](../../src/artifacts/audio.rs),
[inspection and provider hosts](../../src/audio.rs),
[contract and `lint_file` tests](../../tests/audio.rs),
[deadline tests](../../omnicaliber-cli/tests/adapter_deadlines.rs), and
[example rule tests](../../examples/audio-lint.rs).

## Grounded evidence

`Document::from_snapshot` shall bind transcripts to original audio bytes.
`from_transcription` remains available for legacy analysis; grounding its results
shall fail until original bytes are supplied through the snapshot constructor.
The command provider shall capture bytes before transcription and reject changed
bytes afterward. Hosts must keep the file unchanged throughout the call.
The runnable example shall use shared grounded findings and reporting, retaining
all cue intervals, provider metadata, and original content identity.
See [evidence provenance](evidence.md) for precision, migration, and comparisons.
