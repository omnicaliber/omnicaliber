"""Replay private, synthetic observations without a provider."""

import json
import tempfile
import unittest
from pathlib import Path
from typing import Any

from decision_reuse import SECOND, WEEK, compare


class Replay(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.manifest = Path(folder.name) / "jobs.json"
        self.jobs: list[dict[str, Any]] = []

    def job(
        self,
        start: int,
        end: int | None,
        *,
        keys: list[str] | None = None,
        sharing: str = "snapshot_and_remote",
        usd: float | None = None,
        **options: object,
    ) -> None:
        name = str(len(self.jobs))
        job = {
            "trace": name,
            "runner": "ci",
            "cache": name,
            "scope": "route",
            "reader": True,
            "writer": False,
        }
        header = {
            "version": 2,
            "study": options.pop("study", "a"),
            "ttl": options.pop("ttl", 1000000),
            "start": start,
        }
        rows = [header]
        outcome = options.pop("outcome", "write")
        for i, key in enumerate(keys or ["x"]):
            rows.append(
                {
                    "id": i,
                    "start": start,
                    "key": key,
                    "document": "d",
                    "sharing": sharing,
                }
            )
            if end is not None:
                rows.append({"id": i, "end": end, "outcome": outcome, "usd": usd})
        self.manifest.with_name(name).write_text(
            "".join(json.dumps(r) + "\n" for r in rows)
        )
        job.update(options)
        self.jobs.append(job)
        self.manifest.write_text(json.dumps(self.jobs))

    def test_only_completed_writes_and_published_snapshots_count(self) -> None:
        self.job(1, 10, writer=True, snapshot=[11, 20])
        self.job(9, 12)
        self.job(15, 18, usd=0.2)
        self.job(21, 23, usd=0.3)
        self.job(WEEK + 2, WEEK + 4, runner="device")
        report = compare(self.manifest)
        self.assertEqual(report["local"]["counts"], {"misses": 5})
        self.assertEqual(report["snapshot"]["counts"]["ci_hits"], 1)
        shared = report["shared"]
        self.assertEqual(
            shared["counts"],
            {
                "misses": 2,
                "ci_hits": 2,
                "device_hits": 1,
                "avoided_fetches": 3,
                "unknown_costs": 1,
            },
        )
        self.assertEqual(shared["fetch_reduction_fraction"], 0.6)
        self.assertEqual(shared["week_two"], {"device_hits": 1})
        self.assertEqual(shared["avoided_reported_usd"], 0.5)
        self.assertNotIn("route", json.dumps(report))

    def test_remote_review_answers_stay_out_of_snapshots(self) -> None:
        self.job(1, 2, writer=True, snapshot=[3, 4], sharing="remote_only")
        self.job(5, 6, sharing="remote_only", outcome="hit")
        report = compare(self.manifest)
        self.assertEqual(report["shared"]["counts"], {"misses": 1, "ci_hits": 1})
        self.assertEqual(report["snapshot"]["counts"]["unresolved_hits"], 1)

    def test_capture_excludes_pending_and_untrusted_writes(self) -> None:
        self.job(1, 5, cache="same", keys=["other"])
        self.job(6, 12, cache="same", writer=True, snapshot=[10, 15])
        self.job(16, 19, keys=["x", "other"])
        report = compare(self.manifest)
        self.assertEqual(report["snapshot"]["counts"], {"misses": 4})
        self.assertEqual(report["shared"]["counts"]["ci_hits"], 1)

    def test_access_routing_and_both_expirations(self) -> None:
        self.job(1, 2, writer=True, ttl=2, snapshot=[3, 4])
        self.job(5, 6, reader=False)
        self.job(7, 8, scope=None)
        self.job(9, 10, scope="different")
        self.job(11, 12, sharing="none")
        self.job(SECOND, SECOND + 1, ttl=1)
        self.job(2 * SECOND, 2 * SECOND + 1)
        for report in compare(self.manifest).values():
            self.assertEqual(report["counts"], {"misses": 7})

    def test_batch_bound_and_missing_evidence(self) -> None:
        self.job(1, 2, keys=["x", "x", "y", "z"])
        self.job(3, None, writer=True)
        self.job(4, 5, writer=True, outcome="failure")
        self.job(6, 7, outcome="hit")
        report = compare(self.manifest, 2)["shared"]
        self.assertEqual(
            report["counts"],
            {"misses": 4, "incomplete": 1, "failures": 1, "unresolved_hits": 1},
        )
        self.assertEqual(report["ideal_batches"], 3)
        self.assertEqual(report["distinct_document_keys"], 4)

    def test_persistent_local_cache(self) -> None:
        self.job(1, 2, cache="persistent")
        self.job(3, 4, cache="persistent", outcome="hit")
        self.assertEqual(
            compare(self.manifest)["local"]["counts"], {"misses": 1, "local_hits": 1}
        )

    def test_mixed_studies_fail(self) -> None:
        self.job(1, 2)
        self.job(3, 4, study="b")
        with self.assertRaises(ValueError):
            compare(self.manifest)

    def test_overlapping_hit_joins_only_its_own_job(self) -> None:
        self.job(1, 8, writer=True)
        trace = self.manifest.with_name("0")
        with trace.open("a") as stream:
            stream.write(
                '{"id":1,"start":3,"key":"x","document":"d","sharing":"snapshot_and_remote"}\n'
            )
            stream.write('{"id":1,"end":9,"outcome":"hit","usd":null}\n')
        self.job(4, 10)
        counts = compare(self.manifest)["shared"]["counts"]
        self.assertEqual(counts, {"misses": 2, "coalesced": 1})

    def test_early_shared_expiry_can_displace_a_later_local_hit(self) -> None:
        self.job(0, 1, ttl=10, writer=True, snapshot=[2, 3])
        self.job(9 * SECOND, 9 * SECOND + 1, ttl=10, cache="b")
        self.job(11 * SECOND, 11 * SECOND + 1, ttl=10, cache="b", outcome="hit")
        report = compare(self.manifest)
        self.assertEqual(report["local"]["counts"], {"misses": 2, "local_hits": 1})
        for policy in ("shared", "snapshot"):
            self.assertEqual(report[policy]["counts"]["unresolved_hits"], 1)
            self.assertIsNone(report[policy]["fetch_reduction_fraction"])
