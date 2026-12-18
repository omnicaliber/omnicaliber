"""Exercise the snapshot boundary with a live WAL and synthetic answers."""

import hashlib
import json
import sqlite3
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

import decision_snapshot as snap


class Snapshot(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.cache = self.root / "restored"
        self.file = self.root / "snapshot"
        self.db = sqlite3.connect(self.root / snap.DATABASE)
        self.addCleanup(self.db.close)
        self.db.executescript("""
            PRAGMA journal_mode=WAL;
            CREATE TABLE decisions_v1(key TEXT PRIMARY KEY,value TEXT,expires INTEGER);
            CREATE TABLE other(content TEXT);
            INSERT INTO other VALUES('private-url');
        """)
        self.row = {
            "cost_usd": 0.0125,
            "created": 100,
            "expires": 200,
            "answers": {"a": 0.0},
            "snapshot_namespace": snap.digest("team"),
        }
        self.insert("first", self.row)
        self.db.commit()

    def insert(self, key: str, row: dict) -> None:
        self.db.execute(
            "INSERT INTO decisions_v1 VALUES(?,?,?)",
            (snap.digest(key), json.dumps(row), row["expires"]),
        )

    def export(self) -> dict:
        with patch("decision_snapshot.time.time", return_value=150):
            return snap.capture(self.root, self.file, "project", "team")

    def load(self, at: int = 160, ttl: int = 1000) -> dict:
        with patch("decision_snapshot.time.time", return_value=at):
            return snap.restore(
                self.file,
                self.cache,
                "project",
                "team",
                hashlib.sha256(self.file.read_bytes()).hexdigest(),
                ttl,
            )

    def test_committed_eligible_rows_only(self) -> None:
        self.insert("other", {**self.row, "snapshot_namespace": snap.digest("other")})
        self.insert("expired", {**self.row, "expires": 150})
        self.insert(
            "grounded",
            {"created": 100, "expires": 175, "answers": {"private-label": 1}},
        )
        self.db.commit()
        self.insert("pending", self.row)
        receipt = self.export()
        self.assertEqual(receipt["exported"], 1)
        self.assertEqual(receipt["omitted"], 3)
        raw = self.file.read_bytes()
        self.assertEqual(receipt["sha256"], hashlib.sha256(raw).hexdigest())
        self.assertNotIn(b"private", raw)
        self.assertEqual(self.load()["restored"], 1)
        with closing(sqlite3.connect(self.cache / snap.DATABASE)) as db:
            rows = db.execute("SELECT key,value,expires FROM decisions_v1").fetchall()
            self.assertEqual(len(rows), 1)
            self.assertEqual(rows[0][0], snap.digest("first"))
            self.assertEqual(json.loads(rows[0][1]), self.row)
            self.assertEqual(rows[0][2], 200)

    def test_invalid_cost(self) -> None:
        for cost in (-1, True, "0", None, float("inf"), float("nan")):
            with self.subTest(cost=cost), self.assertRaises(ValueError):
                snap.validate(snap.digest("first"), {**self.row, "cost_usd": cost}, 150)

    def test_no_overwrite(self) -> None:
        self.export()
        with self.assertRaises(FileExistsError):
            self.export()
        self.cache.mkdir()
        (self.cache / snap.DATABASE).write_bytes(b"existing")
        with self.assertRaises(FileExistsError):
            self.load()
        self.assertEqual((self.cache / snap.DATABASE).read_bytes(), b"existing")

    def test_current_ttl_and_stored_expiry(self) -> None:
        self.insert("newer", {**self.row, "created": 145, "expires": 300})
        self.db.commit()
        self.export()
        self.assertEqual(self.load(160, 60), {"restored": 1, "expired": 1})
        self.cache = self.root / "later"
        self.assertEqual(self.load(200), {"restored": 1, "expired": 1})
        self.cache = self.root / "stale"
        with self.assertRaisesRegex(ValueError, "no current"):
            self.load(300)
        self.assertFalse(self.cache.exists())

    def test_reject_scope_digest_and_namespace_mismatch(self) -> None:
        sha = self.export()["sha256"]
        for scope, ns, expected in [
            ("other", "team", sha),
            ("project", "bad", sha),
            ("project", "team", "0" * 64),
        ]:
            with self.assertRaises(ValueError):
                snap.restore(self.file, self.cache, scope, ns, expected)
            self.assertFalse(self.cache.exists())

    def test_malformed_late_row_leaves_no_cache(self) -> None:
        self.export()
        original = self.file.read_bytes()
        for change in (
            {"answers": {"\ud800": 0.5}},
            {"answers": {"a": True}},
            {"answers": {"a": 1.1}},
            {"citations": []},
            {"created": 151},
            {"expires": 150},
            {"snapshot_namespace": "bad"},
        ):
            self.file.write_bytes(
                original
                + snap.encode(
                    {"key": snap.digest("new"), "value": {**self.row, **change}}
                )
            )
            with self.assertRaises(ValueError):
                self.load()
            self.assertFalse(self.cache.exists())
        self.file.write_bytes(original + original.splitlines(keepends=True)[1])
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.load()

    def test_empty_and_invalid_exports_fail_closed(self) -> None:
        self.db.execute("UPDATE decisions_v1 SET expires=201")
        self.db.commit()
        with self.assertRaisesRegex(ValueError, "inconsistent"):
            self.export()
        self.db.execute("DELETE FROM decisions_v1")
        self.db.commit()
        with self.assertRaisesRegex(ValueError, "no eligible"):
            self.export()
        self.assertFalse(self.file.exists())

    def test_reject_wrong_headers_and_oversized_snapshot(self) -> None:
        self.export()
        raw = self.file.read_bytes()
        with (
            patch.object(snap, "MAX_BYTES", len(raw) - 1),
            self.assertRaises(ValueError),
        ):
            self.load()
        first, rest = raw.split(b"\n", 1)
        for change in (
            {"format": "unknown"},
            {"key": "unsupported"},
            {"captured": 161},
        ):
            self.file.write_bytes(snap.encode({**json.loads(first), **change}) + rest)
            with self.assertRaisesRegex(ValueError, "incompatible"):
                self.load()
        self.assertFalse(self.cache.exists())

    def test_install_failure_allows_retry(self) -> None:
        self.export()
        with (
            patch.object(snap.os, "link", side_effect=OSError),
            self.assertRaises(OSError),
        ):
            self.load()
        self.assertFalse(self.cache.exists())
        self.assertEqual(self.load()["restored"], 1)
