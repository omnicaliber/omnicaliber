//! CLI format selection and parsed input dispatch.
use clap::builder::{PossibleValuesParser, TypedValueParser};
pub(crate) use omnicaliber_core::execution::input::InputDocument;
use omnicaliber_core::{
    Document,
    artifacts::{email, html, image, pdf, structured, svg},
    rules::Rule,
};
use std::path::Path;

pub(crate) use omnicaliber_core::formats::Format;

pub(crate) fn format_parser() -> impl TypedValueParser<Value = Format> {
    PossibleValuesParser::new(
        Format::all()
            .filter(|format| format.cli_supported())
            .map(Format::name),
    )
    .map(|name| Format::from_name(&name).unwrap_or_else(|| unreachable!("registry name")))
}

pub(crate) trait FormatOptions: Sized {
    fn select(explicit: Option<Self>, path: &Path) -> Self;
    fn validate(
        self,
        rules: &[Rule],
        references: bool,
        fields_selected: bool,
    ) -> Result<(), String>;
}

impl FormatOptions for Format {
    fn select(explicit: Option<Self>, path: &Path) -> Self {
        explicit.unwrap_or_else(|| {
            Self::from_path(path)
                .filter(|format| format.cli_supported())
                .unwrap_or(Self::Markdown)
        })
    }

    fn validate(
        self,
        rules: &[Rule],
        references: bool,
        fields_selected: bool,
    ) -> Result<(), String> {
        if !self.cli_supported() {
            return Err(format!(
                "{} input requires a configured extractor",
                self.name()
            ));
        }
        if matches!(self, Self::Pdf | Self::Docx) {
            if references {
                return Err("reference checks require Markdown input".into());
            }
            let parent_rules: Vec<_> = rules
                .iter()
                .filter(|rule| {
                    rule.metadata().analysis()
                        != omnicaliber_core::rules::catalog::Analysis::ImagePixels
                })
                .cloned()
                .collect();
            if matches!(self, Self::Docx) && !parent_rules.is_empty() {
                return Err(
                    "DOCX input currently supports only omnicaliber/image-visual-jev over embedded images"
                        .into(),
                );
            }
            let (prose, parent_rules): (Vec<_>, Vec<_>) =
                parent_rules.into_iter().partition(|rule| {
                    rule.metadata().analysis() == omnicaliber_core::rules::catalog::Analysis::Prose
                });
            omnicaliber_core::execution::applicability::Runner::asynchronous(
                omnicaliber_core::formats::InputKind::Prose,
            )
            .validate(&prose, false, fields_selected)
            .map_err(|e| e.to_string())?;
            return omnicaliber_core::execution::applicability::Runner::asynchronous(
                self.input_kind(),
            )
            .validate(&parent_rules, false, fields_selected)
            .map_err(|e| e.to_string());
        }
        omnicaliber_core::execution::applicability::Runner::asynchronous(self.input_kind())
            .validate(rules, references, fields_selected)
            .map_err(|error| error.to_string())
    }
}

pub(crate) enum LoadedInput {
    Pdf(pdf::Document),
    PdfText(pdf::text::Document),
    Text(String),
    Image(image::Document),
    Website(omnicaliber_core::artifacts::website::Document),
}

pub(crate) fn parse_document<'a>(
    input: &'a LoadedInput,
    rules: &[Rule],
    format: Format,
) -> Result<InputDocument<'a>, String> {
    let source = match input {
        LoadedInput::PdfText(document) => return Ok(InputDocument::PdfText(document)),
        LoadedInput::Pdf(document) => return Ok(InputDocument::Pdf(document)),
        LoadedInput::Image(document) => return Ok(InputDocument::Image(document)),
        LoadedInput::Website(document) => return Ok(InputDocument::Website(document)),
        LoadedInput::Text(source) => source,
    };
    match format {
        Format::Text | Format::Audio => Err("input requires a configured extractor".into()),
        Format::Website => Err("website input requires capture loading".into()),
        Format::Docx => Err("DOCX input requires image extraction".into()),
        Format::Pdf => Err("PDF input requires binary loading".into()),
        Format::Email => email::Document::parse(source).map(InputDocument::Email),
        Format::Json => structured::Document::parse_json(source)
            .map(structured::Input::from_document)
            .map(InputDocument::Structured),
        Format::Yaml => structured::Document::parse_yaml(source)
            .map(structured::Input::from_document)
            .map(InputDocument::Structured),
        Format::Csv => Ok(InputDocument::Structured(structured::Input::parse_csv(
            source,
        ))),
        Format::Jsonl => Ok(InputDocument::Structured(structured::Input::parse_jsonl(
            source,
        ))),
        Format::Image => Err("image input requires an OCR backend".into()),
        Format::Svg => svg::Document::parse(source)
            .map(Box::new)
            .map(InputDocument::Svg),
        Format::Html => html::Document::parse(source)
            .map(InputDocument::Html)
            .map_err(|error| error.to_string()),
        Format::Markdown => {
            let document = if rules.iter().any(|rule| {
                rule.metadata().analysis()
                    == omnicaliber_core::rules::catalog::Analysis::MarkdownMetadata
            }) {
                Document::parse_with_front_matter(source).map_err(|error| error.to_string())?
            } else {
                Document::parse(source)
            };
            Ok(InputDocument::Markdown(document))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Format, FormatOptions, format_parser};
    use clap::Parser;
    use std::path::Path;

    #[derive(Parser)]
    struct Args {
        #[arg(long, value_parser = format_parser())]
        format: Format,
    }

    #[test]
    fn cli_values_and_aliases_agree_with_core() {
        for format in Format::all() {
            let parsed = Args::try_parse_from(["test", "--format", format.name()]);
            if !format.cli_supported() {
                assert!(parsed.is_err());
                continue;
            }
            assert_eq!(parsed.map(|args| args.format).ok(), Some(format));
            for extension in format.extensions() {
                assert_eq!(
                    Format::select(None, Path::new(&format!("file.{extension}"))),
                    format
                );
            }
        }
        assert_eq!(
            Format::select(None, Path::new("file.unknown")),
            Format::Markdown
        );
        assert_eq!(
            Format::select(Some(Format::Yaml), Path::new("file.json")),
            Format::Yaml
        );
    }
}
