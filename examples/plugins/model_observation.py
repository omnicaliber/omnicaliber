"""Cache a provider's urgency score and apply the current review threshold."""

import hashlib
import json
from collections.abc import Iterable
from dataclasses import dataclass
from typing import Literal

from omnicaliber_worker import Document, DocumentFinding, DocumentRule, Worker


@dataclass
class FakeProvider:
    """One local operation per miss, with a hard limit per worker process."""

    calls: int = 0

    def predict(self, request: dict) -> dict:
        if self.calls >= 32:
            raise RuntimeError("Provider call limit reached")
        self.calls += 1
        text = request["text"]
        if request["ignore_case"]:
            text = text.lower()
        return {"complete": True, "score": 90 if "urgent" in text else 10}


def score_of(value: object) -> int:
    if isinstance(value, dict) and value.get("complete") is True:
        score = value.get("score")
        if type(score) is int and 0 <= score <= 100:
            return score
    raise ValueError("Incomplete or invalid urgency observation")


def urgency(provider: FakeProvider) -> DocumentRule:
    def check(document: Document, options: dict) -> Iterable[DocumentFinding]:
        request = {
            "text": document.source,
            "model": options.get("model", "fake-v1"),
            "prompt": options.get("prompt", "Rate urgency from 0 to 100."),
            "ignore_case": options.get("ignore_case", True),
            "visibility": options.get("visibility", "public"),
        }
        body = json.dumps(request, sort_keys=True, allow_nan=False).encode()
        if len(body) > 65536:
            raise ValueError("Provider request exceeds 64 KiB")
        key = hashlib.sha256(body).hexdigest()
        ttl = options.get("ttl_seconds", 300)
        errors = []

        def cache(
            action: Literal["get", "put", "invalidate"], value: str | None = None
        ) -> dict:
            return document.cache(
                action, key, "urgency-v1", ttl_seconds=ttl, value=value
            )

        score = None
        refresh = options.get("refresh", False)
        reply = cache("invalidate" if refresh else "get")
        status = reply["status"]
        if not refresh and status == "hit":
            try:
                score = score_of(json.loads(reply["value"]))
            except ValueError:
                errors.append("Invalid cached observation")
        elif status not in {"disabled", "miss", "expired", "invalidated"}:
            errors.append(f"Cache lookup failed ({status})")

        if score is None:
            try:
                score = score_of(provider.predict(request))
            except (OSError, RuntimeError, ValueError) as error:
                errors.append(f"Urgency provider failed ({type(error).__name__})")
                raise RuntimeError(". ".join(errors)) from None
            if status != "disabled":
                value = json.dumps({"complete": True, "score": score})
                write = cache("put", value)["status"]
                if write != "stored":
                    errors.append(f"Cache write failed ({write})")

        document.report_targets(1)
        if score >= options.get("threshold", 80):
            yield document.file_finding(f"Review urgent wording (score {score}).")
        if errors:
            raise RuntimeError(". ".join(errors))

    return DocumentRule(check)


if __name__ == "__main__":
    Worker("example", "1.0.0", {"urgency": urgency(FakeProvider())}).serve()
