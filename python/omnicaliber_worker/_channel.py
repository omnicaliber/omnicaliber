"""The worker's private end of the host's pipes."""

from __future__ import annotations

import io
import json
import os
import sys
from collections.abc import Generator
from contextlib import contextmanager, redirect_stdout
from typing import Any, BinaryIO, Protocol, TextIO


class _Format(Protocol):
    def read(self, reader: BinaryIO) -> dict | None: ...
    def encode(self, message: dict) -> bytes: ...


class _Json:
    """One line for each message."""

    def read(self, reader: BinaryIO) -> dict | None:
        line = reader.readline()
        return json.loads(line.decode()) if line else None

    def encode(self, message: dict) -> bytes:
        return json.dumps(message).encode() + b"\n"


class _Msgpack:
    """MessagePack after its length, as four big-endian bytes."""

    def __init__(self) -> None:
        # A worker that gets JSON needs no packages.
        try:
            import msgpack
        except ImportError as error:
            raise RuntimeError(
                "this plugin's manifest sets `encoding` to `msgpack`, so its Python "
                "needs the `msgpack` package"
            ) from error
        self._pack = msgpack.packb
        self._unpack = msgpack.unpackb

    def read(self, reader: BinaryIO) -> dict | None:
        prefix = reader.read(4)
        if not prefix:
            return None
        length = int.from_bytes(prefix, "big")
        body = reader.read(length)
        if len(prefix) < 4 or len(body) < length:
            raise EOFError("the host closed the channel inside a message")
        return self._unpack(body)

    def encode(self, message: dict) -> bytes:
        body = self._pack(message)
        return len(body).to_bytes(4, "big") + body


class Channel:
    """Messages in the format of the host's first one."""

    def __init__(self, reader: io.BufferedReader[Any], writer: BinaryIO) -> None:
        self._reader = reader
        self._writer = writer
        self._format: _Format | None = None

    def _detect(self) -> _Format:
        if self._format is None:
            # As the first byte of a length, `{` would mean a message over 1 GiB.
            json_text = self._reader.peek(1)[:1] in (b"{", b"")
            self._format = _Json() if json_text else _Msgpack()
        return self._format

    def read(self) -> dict | None:
        """Return the next message, or `None` when the host is done."""
        return self._detect().read(self._reader)

    def write(self, message: dict) -> None:
        self._writer.write(self._detect().encode(message))
        self._writer.flush()

    def exchange(self, message: dict) -> object:
        self.write(message)
        return self.read()


class _TextWriter(io.BytesIO):
    """Passes bytes on to a text stream."""

    def __init__(self, text: TextIO) -> None:
        super().__init__()
        self._text = text

    def write(self, data: bytes) -> int:  # ty: ignore[incompatible-method-override]
        return self._text.write(data.decode())


@contextmanager
def standard_streams() -> Generator[Channel]:
    """Take over standard input and output for the protocol.

    A rule's `print`, and the programs that it runs, then write to standard error
    and read nothing, so they can't break the messages.
    """
    reader, writer = sys.stdin, sys.stdout
    try:
        descriptors = reader.fileno(), writer.fileno()
    except io.UnsupportedOperation:
        # A test supplied its own streams.
        incoming = io.BufferedReader(io.BytesIO(reader.read().encode()))
        with redirect_stdout(sys.stderr):
            yield Channel(incoming, _TextWriter(writer))
        return
    with (
        open(os.dup(descriptors[0]), "rb") as incoming,
        open(os.dup(descriptors[1]), "wb") as outgoing,
        open(os.devnull) as nothing,
        redirect_stdout(sys.stderr),
    ):
        os.dup2(nothing.fileno(), descriptors[0])
        os.dup2(sys.stderr.fileno(), descriptors[1])
        yield Channel(incoming, outgoing)
