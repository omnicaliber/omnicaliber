//! Shared prose, source mapping, and custom frequency rule contracts.
#![allow(
    clippy::unwrap_used,
    reason = "test failures identify invalid fixtures"
)]

use omnicaliber_core::artifacts::markdown::{Document, FrequencyPolicy, TextIndex};

#[test]
fn shared_word_counts() {
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../examples/frequency-cases.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let document = Document::parse(case["source"].as_str().unwrap());
        assert_eq!(
            document.prose().words() as u64,
            case["words"].as_u64().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn custom_literal_and_regex_detectors_preserve_fragments() {
    let source = "😀 ve**ry** &amp; very `very`\n\n<pre>very</pre>";
    let view = Document::parse(source).prose();
    let matches = view.find("very").unwrap();
    assert_eq!(matches.len(), 2);
    let fragments: Vec<_> = matches[0]
        .spans
        .iter()
        .map(|span| &source[span.clone()])
        .collect();
    assert_eq!(fragments, ["ve", "ry"]);
    let regex = regex::Regex::new(r"very").unwrap();
    let result = view
        .frequency(
            regex.find_iter(view.text()).map(|m| m.range()),
            FrequencyPolicy::new(100.0, 50.0).unwrap(),
        )
        .unwrap();
    assert_eq!(result.words, 2);
    assert!((result.rate - 100.0).abs() < f64::EPSILON);
    assert!(result.exceeded);
    assert_eq!(result.occurrences, matches);
    let entity = view.find("&").unwrap();
    assert_eq!(&source[entity[0].spans[0].clone()], "&amp;");
}

#[test]
fn mapping_units_entities_escapes_and_invalid_ranges() {
    let source = "😀 na&#239;ve \\* &NotEqualTilde;";
    let view = Document::parse(source).prose();
    assert!(view.text().starts_with("😀 naïve * ≂̸"));
    let scalar = view.text_range(2..7, TextIndex::Scalar).unwrap();
    let utf16 = view.text_range(3..8, TextIndex::Utf16).unwrap();
    assert_eq!(scalar, utf16);
    let occurrence = view.occurrence(scalar).unwrap();
    assert_eq!(occurrence.spans, vec![5..15]);
    let entity = view.find("̸").unwrap();
    assert_eq!(&source[entity[0].spans[0].clone()], "&NotEqualTilde;");
    assert!(view.text_range(1..2, TextIndex::Utf16).is_err());
    assert!(view.occurrence(1..2).is_err());
    assert!(view.occurrence(0..usize::MAX).is_err());
    assert!(view.occurrence(0..0).is_err());
    assert!(view.find("").is_err());
}

#[test]
fn boundaries_and_policy() {
    let view = Document::parse("one—two").prose();
    let matches = view.find("—").unwrap();
    let range = matches[0].text.clone();
    for maximum in [500.0, 501.0] {
        let result = view
            .frequency(
                [range.clone(), range.clone()],
                FrequencyPolicy::new(1000.0, maximum).unwrap(),
            )
            .unwrap();
        assert!(!result.exceeded);
        assert_eq!(result.occurrences.len(), 1);
    }
    assert!(
        view.frequency([range], FrequencyPolicy::new(1000.0, 499.0).unwrap())
            .unwrap()
            .exceeded
    );
    let view = Document::parse("—").prose();
    let result = view
        .frequency(
            view.find("—").unwrap().into_iter().map(|m| m.text),
            FrequencyPolicy::new(1000.0, 0.0).unwrap(),
        )
        .unwrap();
    assert!(!result.exceeded);
    assert!(result.rate.abs() < f64::EPSILON);
    for (per, max) in [
        (0.0, 1.0),
        (-1.0, 1.0),
        (f64::NAN, 1.0),
        (1.0, -1.0),
        (1.0, f64::INFINITY),
    ] {
        assert!(FrequencyPolicy::new(per, max).is_err());
    }
}

#[test]
fn normalization_avoids_intermediate_overflow() {
    let view = Document::parse("very very").prose();
    let result = view
        .frequency(
            view.find("very").unwrap().into_iter().map(|m| m.text),
            FrequencyPolicy::new(f64::MAX, f64::MAX).unwrap(),
        )
        .unwrap();
    assert!(result.rate.is_finite());
    assert!(!result.exceeded);
}

#[test]
fn edit_target_maps_fix_ranges_to_byte_exact_source() {
    use omnicaliber_core::artifacts::prose::ProseBuilder;
    // "ab" and "cd" map byte-for-byte; the five-byte entity decodes to a single
    // prose char, so it is a non-literal fragment spanning source 2..7.
    let source = "ab&amp;cd";
    let mut builder = ProseBuilder::new(source);
    builder.push("ab", 0..2).unwrap();
    builder.push("&", 2..7).unwrap();
    builder.push("cd", 7..9).unwrap();
    let prose = builder.finish();
    assert_eq!(prose.text(), "ab&cd");

    // A literal sub-range maps precisely; spanning the whole run folds the entity
    // in as its complete source spelling.
    assert_eq!(prose.edit_target(0..1), Some(0..1));
    assert_eq!(prose.edit_target(0..5), Some(0..9));
    // An edit that covers the entity whole may replace its envelope.
    assert_eq!(prose.edit_target(2..3), Some(2..7));

    // Insertions bind to the following literal fragment's start, falling back to
    // the preceding fragment's end at the document edges.
    assert_eq!(prose.edit_target(0..0), Some(0..0));
    assert_eq!(prose.edit_target(2..2), Some(2..2)); // after "ab", before the entity
    assert_eq!(prose.edit_target(3..3), Some(7..7)); // after the entity, before "cd"
    assert_eq!(prose.edit_target(5..5), Some(9..9));

    // Reversed, out-of-bounds, and split-code-point ranges have no target.
    assert_eq!(
        prose.edit_target(std::ops::Range { start: 3, end: 1 }),
        None
    );
    assert_eq!(prose.edit_target(0..99), None);
}

#[test]
fn edit_target_rejects_partial_non_literal_coverage() {
    use omnicaliber_core::artifacts::prose::ProseBuilder;
    // A non-literal fragment that decodes to two prose chars: an edit landing
    // inside it, rather than covering it whole, has no byte-exact target.
    let source = "ab&amp;cd";
    let mut builder = ProseBuilder::new(source);
    builder.push("ab", 0..2).unwrap();
    builder.push("XY", 2..7).unwrap();
    builder.push("cd", 7..9).unwrap();
    let prose = builder.finish();
    assert_eq!(prose.text(), "abXYcd");

    assert_eq!(prose.edit_target(2..4), Some(2..7)); // whole entity: allowed
    assert_eq!(prose.edit_target(2..3), None); // only "X" of the entity
    assert_eq!(prose.edit_target(1..3), None); // "b" plus only "X"
    assert_eq!(prose.edit_target(3..3), None); // insertion inside the entity

    // A split-code-point prose range has no target either.
    let mut multibyte = ProseBuilder::new("é");
    multibyte.push("é", 0..2).unwrap();
    let multibyte = multibyte.finish();
    assert_eq!(multibyte.edit_target(0..1), None);
    assert_eq!(multibyte.edit_target(1..1), None);
}

#[test]
fn edit_target_insertion_at_a_boundary_prefers_the_following_literal() {
    use omnicaliber_core::artifacts::prose::ProseBuilder;
    // Two literal fragments with stripped markup between them: their source ranges
    // are non-contiguous (0..1 and 4..5) but decode to adjacent prose "xy".
    let source = "xMMMy";
    let mut builder = ProseBuilder::new(source);
    builder.push("x", 0..1).unwrap();
    builder.push("y", 4..5).unwrap();
    let prose = builder.finish();
    assert_eq!(prose.text(), "xy");

    // An insertion at the boundary binds to the following fragment's source start,
    // not the preceding fragment's end (0..1 would be the preceding choice).
    assert_eq!(prose.edit_target(1..1), Some(4..4));
    // A nonempty edit spanning the source gap is not one contiguous range.
    assert_eq!(prose.edit_target(0..2), None);
}

#[test]
fn adapter_builder_validates_ranges_and_preserves_reordered_evidence() {
    use omnicaliber_core::artifacts::prose::ProseBuilder;
    let source = "one two café";
    let mut builder = ProseBuilder::new(source);
    assert!(builder.push("x", 100..101).is_err());
    assert!(builder.push("x", 0..0).is_err());
    assert!(builder.push("x", 12..13).is_err());
    assert!(builder.push("", 0..1).is_err());
    builder.push("two", 4..7).unwrap();
    builder.push("one", 0..3).unwrap();
    let prose = builder.finish();
    assert_eq!(prose.words(), 1);
    assert_eq!(prose.find("twoone").unwrap()[0].spans, [4..7, 0..3]);
}
