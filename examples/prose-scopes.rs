//! Inspect structural selection and reuse it for a custom editorial detector.
use omnicaliber_core::{
    artifacts::markdown::Document,
    artifacts::scopes::{ProseScope, ProseSelector},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let document =
        Document::parse("very useful\n\n> very useful\n\n## Technical definitions\nvery useful\n");
    let prose = document.prose();
    let policy = ProseScope {
        include: Vec::new(),
        exclude: vec![
            ProseSelector::Quotation,
            ProseSelector::Section("Technical definitions".into()),
        ],
    };
    let selection = policy.select(&document, &prose)?;
    println!("Regions: {:?}", selection.regions());
    println!("Included: {:?}", selection.included());
    println!("Excluded: {:?}", selection.excluded());
    for occurrence in prose.find("very")? {
        if let Some(selected) = selection.occurrence(occurrence.text)? {
            println!("Consider a precise modifier at {:?}", selected.spans);
        }
    }
    Ok(())
}
