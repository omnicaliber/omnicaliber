//! Reproducible local timing harness: parser events versus the public document model.
use std::hint::black_box;
use std::time::Instant;

use omnicaliber_core::artifacts::markdown::Document;

fn measure(name: &str, source: &str, operation: impl Fn(&str)) {
    for _ in 0..10 {
        operation(black_box(source));
    }
    let mut samples = Vec::with_capacity(100);
    for _ in 0..100 {
        let start = Instant::now();
        operation(black_box(source));
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    println!(
        "{name}: {} bytes, p50={:?}, p95={:?}",
        source.len(),
        samples[50],
        samples[95]
    );
}

fn main() {
    let small = "# Requirements\n\n- **MUST** retain [source][s].\n\n[s]: /source\n";
    let large = small.repeat(10_000);
    let delimiters = "a**b*c_d__e* &amp; [missing] ".repeat(10_000);
    for (name, source) in [
        ("small", small),
        ("large", large.as_str()),
        ("delimiters", delimiters.as_str()),
    ] {
        measure(&format!("{name}/events"), source, |s| {
            for event in pulldown_cmark::Parser::new(s).into_offset_iter() {
                black_box(event);
            }
        });
        measure(&format!("{name}/document"), source, |s| {
            black_box(Document::parse(s));
        });
        measure(&format!("{name}/document+lines"), source, |s| {
            let document = Document::parse(s);
            black_box(document.position(s.len()));
            black_box(document);
        });
    }
}
