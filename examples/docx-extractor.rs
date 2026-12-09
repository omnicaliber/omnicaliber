//! Extract DOCX to a provenance envelope for the structured-input rules.
use omnicaliber_core::docx::Xberg;
use std::{io::Read, process::ExitCode};

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match extract().await {
        Ok(warnings) => {
            if warnings {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

async fn extract() -> Result<bool, Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, rest @ ..] = args.as_slice() else {
        return Err("usage: docx-extractor FILE.docx [XBERG_EXECUTABLE]".into());
    };
    if rest.len() > 1 {
        return Err("too many arguments".into());
    }
    let backend = rest.first().map_or_else(Xberg::default, Xberg::new);
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    let result = backend.extract(&bytes).await?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    if result.has_warnings() {
        eprintln!("Xberg reported extraction warnings; usable output retained");
    }
    Ok(result.has_warnings())
}
