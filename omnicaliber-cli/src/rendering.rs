//! Text output consumes captured findings with policy already applied.
use std::path::Path;

pub(crate) struct Renderer<'a> {
    pub verbose: bool,
    pub path: &'a Path,
    pub output: &'a mut Vec<u8>,
}

impl Renderer<'_> {
    pub(crate) fn diagnostic(
        &mut self,
        finding: &omnicaliber_core::execution::run_results::Diagnostic,
    ) -> Result<(), String> {
        if self.verbose {
            use std::io::Write;
            writeln!(self.output, "  producer: {}", finding.producer.runner())
                .map_err(|error| error.to_string())?;
        }
        omnicaliber_core::reporting::write_diagnostic(
            self.output,
            &self.path.display().to_string(),
            finding,
        )
        .map_err(|error| error.to_string())
    }
}
