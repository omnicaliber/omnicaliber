//! Text output consumes captured findings with policy already applied.
use std::path::Path;

pub(crate) struct Renderer<'a> {
    pub detail: omnicaliber_core::reporting::Detail,
    pub path: &'a Path,
    pub output: &'a mut Vec<u8>,
}

impl Renderer<'_> {
    pub(crate) fn diagnostic(
        &mut self,
        finding: &omnicaliber_core::execution::run_results::Diagnostic,
    ) -> Result<(), String> {
        if self.detail == omnicaliber_core::reporting::Detail::Evidence {
            use std::io::Write;
            write!(self.output, "  producer: {}", finding.producer.runner())
                .map_err(|error| error.to_string())?;
            if !finding.derivations.is_empty() {
                write!(self.output, "; via {}", finding.derivations.join(" -> "))
                    .map_err(|error| error.to_string())?;
            }
            writeln!(self.output).map_err(|error| error.to_string())?;
        }
        omnicaliber_core::reporting::write_diagnostic(
            self.output,
            &self.path.display().to_string(),
            finding,
            self.detail,
        )
        .map_err(|error| error.to_string())
    }
}
