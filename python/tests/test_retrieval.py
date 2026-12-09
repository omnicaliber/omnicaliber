"""Python rules use the Rust corpus and original source coordinates."""

import json
import unittest

from omnicaliber import search_corpus, select_corpus


class RetrievalTests(unittest.TestCase):
    def test_exclusions_and_original_bytes(self):
        text = "# Current\nCafé exports.\n## Draft\nUnlimited access.\n"
        sources = json.dumps(
            [
                {
                    "path": "approved.md",
                    "text": text,
                    "markdown": True,
                    "authority": "approved",
                    "scope": "current",
                }
            ]
        )
        result = json.loads(search_corpus(sources, "café", 1))
        self.assertEqual(result["search"]["documents"], [0])
        passage = result["corpus"]["documents"][0]["passages"][0]
        span = passage["span"]
        self.assertEqual(
            text.encode()[span["start"] : span["end"]].decode(), passage["text"]
        )
        self.assertEqual(
            json.loads(search_corpus(sources, "Unlimited", 1))["search"][
                "total_matches"
            ],
            0,
        )
        selected = json.loads(select_corpus(sources, [0]))
        self.assertEqual(selected["evidence"][0]["passages"][0], passage)
        with self.assertRaises(ValueError):
            select_corpus(sources, [100])
        with self.assertRaises(ValueError):
            search_corpus("[]", "exports", 1)
