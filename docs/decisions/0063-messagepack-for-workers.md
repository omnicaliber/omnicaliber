---
status: accepted
date: 2026-12-13
visibility: public
---

# 0063: Let a plugin exchange MessagePack instead of JSON

## Context

[ADR 0062](0062-worker-protocol-2.md#decisions-to-revisit) kept JSON for every
message to a worker and listed that choice to revisit.
internal/638 asks
whether a binary format is worth adding.

JSON suits a script: any language reads it without a library, and a person can read
the messages. But a document is mostly one or two long strings, and JSON has to
escape each newline and quote in them. Both sides then look at every character. A
format that puts a length before each string copies it instead.

## Options

- **JSON only.** Nothing to add.
- **Raw text after a JSON header.** Workers need no library. It doesn't help facts,
  which are many small records, and every worker has to assemble its request from
  two parts.
- **MessagePack.** It has the same data model as JSON, so the
  [protocol schema](../../schemas/worker-protocol/README.md) describes both.
  Python and Node need a small library.
- **Protocol Buffers.** It has its own schema and generated code. Options, reports,
  and attributes are open JSON objects, which it can't describe without wrapping
  them. Python and Node need a larger library.

## Decision

A plugin's manifest may set `encoding` to `msgpack`. The default is `json`, which
doesn't change.

- A MessagePack message follows its length, as four big-endian bytes. The length
  lets a reader take exactly one message, and lets the host refuse an answer that's
  too large before it arrives.
- Both directions of one process use the same format, including decision requests
  and their replies.
- A MessagePack message holds only what JSON can: maps with unique string keys,
  arrays, strings, finite numbers, booleans, and nil. The host rejects anything
  else. A rule therefore can't tell which format carried its request.
- The SDKs recognize the format from the first byte. A JSON request starts with
  `{`, and as the first byte of a length that would mean a message over 1 GiB. A rule
  needs no change, and the library is loaded only when a plugin selects it.

`encoding` isn't part of the protocol version, because it changes no field.

### Comparable tools

We reviewed these on 2026-12-13, with the reasons that each project gave. Several
changed their first choice.

| Tool                                                                               | Choice and reason                                                                                                                                                                                                                                                                         | What we do                                                                                                                                                                                                                                     |
| ---------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Bazel](https://blog.bazel.build/2020/11/11/json-workers.html)                     | Began with Protocol Buffers only, because Bazel already used them. Added JSON after users reported a "heavyweight dependency" and trouble building Python workers.                                                                                                                        | Follow the choice for each worker, named in configuration. Reject Protocol Buffers for the reason that Bazel gives. Depart on the default, which is JSON here.                                                                                 |
| Nushell                                                                            | [Replaced](https://github.com/nushell/nushell/pull/6370) Cap'n Proto with MessagePack, as "much simpler to use and supposed to be fast and small". [Removed](https://github.com/nushell/nushell/pull/6421) Cap'n Proto after a [benchmark](https://github.com/nushell/nushell/pull/6384). | Follow JSON and MessagePack. Depart on how a plugin chooses: Nushell's [writes its format first](https://www.nushell.sh/contributor-book/plugin_protocol_reference.html), and ours is in the manifest, so a script has nothing extra to write. |
| [SWC](https://swc.rs/docs/plugin/ecmascript/compatibility)                         | Replaced rkyv with CBOR. It gave up some speed for a self-describing format, because any change to a field could break a plugin.                                                                                                                                                          | Follow the self-describing format. CBOR would also work. Nushell and Neovim plugins already use MessagePack.                                                                                                                                   |
| [xi-editor](https://raphlinus.github.io/xi/2020/06/27/xi-retrospective.html)       | Kept JSON. Its author's retrospective calls raw parsing speed a solved problem. The trouble was that some languages had slow libraries.                                                                                                                                                   | Follow the lesson that speed depends on a language's library. The plugin's author chooses, because only they know theirs.                                                                                                                      |
| Neovim                                                                             | Uses MessagePack-RPC. One of its developers [pointed out](https://groups.google.com/d/msg/vim_dev/qtw5LdCrHJQ/uDhLZslbDQAJ) that a buffer can hold binary data, which makes invalid JSON.                                                                                                 | Doesn't apply. We send decoded text, and a file that isn't text is skipped.                                                                                                                                                                    |
| [esbuild](https://github.com/evanw/esbuild/blob/main/lib/shared/stdio_protocol.ts) | Its own binary format, "basically JSON with UTF-8 encoding and an additional byte array primitive".                                                                                                                                                                                       | Follow the data model. Reject our own format, because each language would need a new library.                                                                                                                                                  |
| [CimpleO](https://cimpleo.com/blog/messagepack-vs-json-on-devices/), for devices   | Moved one metered link to MessagePack and kept JSON where people read the data. It says that an explicit marker is safer than trying one decoder and then the other.                                                                                                                      | Follow both. The manifest is the marker, and the SDKs' check can't be ambiguous.                                                                                                                                                               |

### Performance

Published benchmarks favor MessagePack over JSON in Rust. Protocol Buffers encode
faster still, but lose that lead on three of the four datasets once a program copies
its data into their types:

- In the [Rust serialization benchmark](https://github.com/djkoloski/rust_serialization_benchmark)
  of 2026-12-08, `rmp-serde` writes 1.9 to 5.4 times as fast as `serde_json` and reads
  1.9 to 8.7 times as fast. `prost` reads about as fast as `rmp-serde`. It writes at
  about half the speed to 2.5 times the speed, including the copy into its own types.
- In Node, the [benchmark of `@msgpack/msgpack`](https://github.com/msgpack/msgpack-javascript#benchmark)
  has `JSON.parse` about 20% faster on an object of small fields.
- We found no published comparison of all three in Python.

None of those messages holds a whole document, so we timed ours once on an Apple
laptop. The benchmark isn't in the repository, because it needs libraries that the
project doesn't use. Each document is sent as both prose and source, in milliseconds:

| Work                              | JSON  | MessagePack | Protocol Buffers | Raw text |
| --------------------------------- | ----- | ----------- | ---------------- | -------- |
| Rust writes a 10 KB document      | 0.011 | 0.001       | 0.001            | 0.001    |
| Python reads it                   | 0.027 | 0.002       | 0.005            | 0.004    |
| Node reads it                     | 0.020 | 0.003       | 0.002            | 0.002    |
| Rust writes 50,000 headings, 7 MB | 5.3   | 3.6         | 4.2              |          |
| Python reads them                 | 37    | 25          | 44               |          |
| Node reads them                   | 19    | 31          | 18               |          |

Python and Node build the same objects that rules read today. That conversion is
most of the cost of Protocol Buffers in Python. We didn't measure a whole run in
each format. For 10 KB documents the table predicts about 0.03 ms saved for each
request, which is small next to most rules.

So MessagePack helps rules that read large documents, and Python rules that read many
facts. A Node rule that reads many facts should keep JSON.

The same work found costs in the host that had nothing to do with the format. It
built a JSON tree before it wrote a request, which took 1.7 to 5.5 times as
long as writing it directly. It moved the rest of a request in memory after each partial
write to a pipe. It serialized facts twice to learn their size. Those are fixed for
both formats.

## Consequences

- A Python plugin that selects MessagePack needs the `msgpack` package, which the
  `omnicaliber[msgpack]` extra installs. The TypeScript package depends on
  `@msgpack/msgpack`. If the library is missing, the rule fails and the message names
  it. `msgpack` without its compiled extension is slower than JSON.
- A worker without an SDK has to read a length and use a library, so examples and
  guides use JSON.
- A `print` in such a worker breaks the messages in either format. The host shows the
  text that it found where a length should be.
- The limit of 8 MiB on facts applies to their JSON size first, so a plugin can't
  receive more by changing its format.
- Golden behavior is in the [rules spec](../requirements/rules.md#message-encodings).

This settles the decision in ADR 0062 about JSON for every message. The rest of that
record is unchanged.
