"""Sandboxed protocol-2 guest: a phrase rule and the `.notes` adapter.

This is the guest half of the ADR 0010 sandboxed tier. It is the byte-for-byte
behavioural twin of the trusted process workers in `examples/plugins/rule.py`
and `examples/plugins/adapter.py`, but it runs as a WebAssembly component with
no filesystem, network, or environment. Offsets on the wire are UTF-8 bytes.

componentize-py maps the exported WIT interface `worker` onto the methods of a
class named after it. A returned ``str`` is the ok value of ``result<string,
string>``; raising ``Err`` is the err value, the sandbox equivalent of a worker
exiting non-zero. The `stress` field is a test-only hook the real protocol never
carries; it lets one component exercise every capability bound.
"""

import json

import componentize_py_types as types
import wit_world  # noqa: F401 - importing the world registers the exports.
from wit_world.exports import Worker as WorkerExport


def _apply_stress(request: dict) -> None:
    """Drive a capability bound on demand so a single guest can test them all."""
    stress = request.get("stress")
    if stress == "cpu":
        while True:  # Trapped by the fuel budget or the epoch deadline.
            pass
    if stress == "memory":
        # Grow far past any sane memory bound; StoreLimits denies the growth.
        buffer = bytearray(16 * 1024 * 1024)
        chunks = [bytes(len(buffer)) for _ in range(256)]
        raise types.Err(f"allocated {len(chunks)} chunks")
    if stress == "filesystem":
        # No directory is preopened, so this open must fail.
        with open("/etc/passwd", encoding="utf-8") as handle:
            raise types.Err(f"read {len(handle.read())} bytes")
    if stress == "network":
        import socket

        socket.create_connection(("example.com", 80), timeout=1).close()
        raise types.Err("opened a socket")


def _cache_probe(payload: dict) -> tuple[str | None, str]:
    """Exercise host storage without importing a WASI service."""
    reply = payload.get("cache_reply", {})
    key = payload["prose"]["text"]
    call = {"operation": "cache@1", "source": key, "revision": "1", "ttl_seconds": 300}
    if not reply:
        return json.dumps(dict(call, id="read", action="get")), ""
    result = reply["result"]
    if reply["id"] == "read":
        if result["status"] == "hit" and result["value"] != "tea":
            raise types.Err("unexpected cached value")
        value = "x" * 65536 if "oversized" in key else "tea"
        return json.dumps(
            dict(call, action="put", id=result["status"], value=value)
        ), ""
    return None, f" ({reply['id']}, {result['status']})"


class Worker(WorkerExport):
    """The exported `worker` interface: `check` for rules, `adapt` for formats."""

    def check(self, request: str) -> str:
        """Run the phrase rule over decoded prose, returning protocol-2 JSON."""
        try:
            payload = json.loads(request)
            _apply_stress(payload)
            if payload.get("protocol") != 2 or payload.get("operation") != "check":
                raise types.Err("expected protocol-2 check request")
            text = payload["prose"]["text"].encode("utf-8")
            # A request can name several rules. This guest has one, so it answers one.
            (check,) = payload["checks"]
            diagnostic = ""
            if payload.get("cache_enabled") and text.startswith(b"cache probe"):
                callback, diagnostic = _cache_probe(payload)
                if callback:
                    return callback
            phrase = check["options"]["phrase"].encode("utf-8")
            if not phrase:
                raise types.Err("phrase must not be empty")
            # Mirror examples/plugins/rule.py: a configured replacement makes each
            # finding carry a safe fix (ADR 0019).
            replacement = check["options"].get("replacement")
            findings = []
            offset = 0
            while (start := text.find(phrase, offset)) >= 0:
                offset = start + len(phrase)
                span = {"start": start, "end": offset}
                fix = (
                    {
                        "safety": "safe",
                        "edits": [{"span": span, "replacement": replacement}],
                    }
                    if replacement is not None
                    else None
                )
                finding = {
                    "location": {"kind": "prose", "span": span},
                    "message": "Avoid this phrase" + diagnostic,
                }
                findings.append(finding if fix is None else {**finding, "fix": fix})
            return json.dumps(
                {
                    "protocol": 2,
                    "request": payload["request"],
                    "export": check["export"],
                    "id": "notes-phrases",
                    "version": "1.0.0",
                    "result": {"findings": findings},
                }
            )
        except types.Err:
            raise
        except Exception as error:
            raise types.Err(str(error)) from error

    def adapt(self, request: str) -> str:
        """Expose the value after 'text: ' on each line of a .notes file."""
        try:
            payload = json.loads(request)
            _apply_stress(payload)
            if payload.get("operation") == "image-ocr" and payload.get("protocol") == 2:
                return _recognize_fixture(payload)
            if payload.get("protocol") != 2 or payload.get("operation") != "adapt":
                raise types.Err("expected protocol-2 adapt request")
            fragments = []
            offset = 0
            for line in payload["source"].splitlines(keepends=True):
                raw = line.encode("utf-8")
                if line.startswith("text: "):
                    value = line[6:].rstrip("\r\n")
                    if value:
                        fragments.extend(
                            [
                                None,
                                {
                                    "text": value,
                                    "span": {
                                        "start": offset + 6,
                                        "end": offset + 6 + len(value.encode("utf-8")),
                                    },
                                },
                            ]
                        )
                offset += len(raw)
            return json.dumps(
                {
                    "protocol": 2,
                    "request": payload["request"],
                    "export": payload["export"],
                    "id": "notes-phrases",
                    "version": "1.0.0",
                    "result": {"snapshot": payload["snapshot"], "fragments": fragments},
                }
            )
        except types.Err:
            raise
        except Exception as error:
            raise types.Err(str(error)) from error


def _recognize_fixture(payload: dict) -> str:
    """A one-glyph OCR fixture. Unknown images cannot support a clean result."""
    glyph = (
        "iVBORw0KGgoAAAANSUhEUgAAAAMAAAAFCAAAAAClGgl+AAAAD0"
        "lEQVR4nGNgAIL/SBAIADvYBfuKhm3NAAAAAElFTkSuQmCC"
    )
    if payload["data_base64"] != glyph:
        raise types.Err("incomplete recognition: unknown raster")
    word = {
        "text": "I",
        "bounds": {"x": 0, "y": 0, "width": 3, "height": 5},
        "line": 1,
    }
    return json.dumps(
        {
            "protocol": 2,
            "request": payload["request"],
            "export": payload["export"],
            "id": "notes-phrases",
            "version": "1.0.0",
            "result": {
                "schema": "recognition@1",
                "complete": True,
                "snapshot": payload["snapshot"],
                "view": {"width": 3, "height": 5, "words": [word]},
            },
        }
    )
