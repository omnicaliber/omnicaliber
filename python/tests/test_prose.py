import re
import unittest

from omnicaliber import Document, FrequencyPolicy


class ProseTests(unittest.TestCase):
    def test_custom_detector_and_shared_metrics(self):
        document = Document("😀 ve**ry** &amp; very `very`\n\n<div>very</div>")
        view = document.prose()
        self.assertIs(view, document.prose())
        matches = [
            view.occurrence(*match.span()) for match in re.finditer("very", view.text)
        ]
        self.assertEqual(matches, list(view.find("very")))
        self.assertEqual(
            [document.source_text(*span) for span in matches[0].spans], ["ve", "ry"]
        )
        result = view.frequency(matches + matches, FrequencyPolicy(50, per=100))
        self.assertEqual(
            (result.count, result.words, result.rate, result.exceeded),
            (2, 2, 100, True),
        )
        self.assertFalse(
            view.frequency(matches, FrequencyPolicy(100, per=100)).exceeded
        )
        self.assertEqual(document.source_text(*view.find("&")[0].spans[0]), "&amp;")

    def test_mapping_and_invalid_inputs(self):
        document = Document("😀 na&#239;ve")
        view = document.prose()
        occurrence = view.occurrence(2, 7)
        self.assertEqual(document.source_text(*occurrence.spans[0]), "na&#239;ve")
        for start, end in [
            (-1, 1),
            (0, 0),
            (0, 99),
            (3, 2),
            (True, 2),
            (0.1, 2),
            (0, 10**100),
        ]:
            with self.assertRaises(ValueError):
                # Exercise runtime validation of invalid argument types.
                view.occurrence(start, end)  # ty: ignore[invalid-argument-type]
        with self.assertRaises(ValueError):
            view.find("")
        with self.assertRaises(ValueError):
            view.frequency(Document("naïve").prose().find("naïve"), FrequencyPolicy(1))
        for maximum, per in [
            (0, 0),
            (-1, 100),
            (0, float("inf")),
            (True, 100),
            (0, "100"),
        ]:
            with self.assertRaises(ValueError):
                # Exercise runtime validation of invalid argument types.
                FrequencyPolicy(maximum, per)  # ty: ignore[invalid-argument-type]

    def test_zero_words_and_no_matches(self):
        view = Document("!!!").prose()
        result = view.frequency(view.find("!"), FrequencyPolicy(0))
        self.assertEqual(
            (result.count, result.words, result.rate, result.exceeded), (3, 0, 0, False)
        )
        self.assertFalse(view.frequency([], FrequencyPolicy(0)).exceeded)
