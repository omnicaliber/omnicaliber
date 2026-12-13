use super::Status;
use crate::{
    artifacts::evidence::ArtifactRef,
    references::{ReferenceKind, ReferenceResolver, Resolution},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

/// Host-captured UTF-8 text. Captures never fetch or refresh during evaluation.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedSource {
    /// Exact target identity returned by the local resolver.
    pub target: ArtifactRef,
    /// Markdown, MDX, or plain text, supplied by the host under its sharing policy.
    pub text: String,
    /// Whether the capture covers the entire source, including qualifications.
    pub complete: bool,
    /// Exact external URLs bound to this capture, without fragment identifiers.
    #[serde(default)]
    pub urls: Vec<String>,
    /// Decoded locator names mapped to original captured UTF-8 byte spans.
    #[serde(default)]
    pub locators: BTreeMap<String, Range<usize>>,
    /// Whether absence from the locator map establishes an invalid locator.
    #[serde(default)]
    pub locators_complete: bool,
}

pub(super) fn resolve<'a>(
    destination: &str,
    from: &ArtifactRef,
    resolver: &dyn ReferenceResolver,
    sources: &'a [CapturedSource],
) -> Result<(&'a CapturedSource, Range<usize>), Status> {
    let (path, fragment) = destination.split_once('#').unwrap_or((destination, ""));
    let matches: Vec<_> = if path.starts_with("https://") || path.starts_with("http://") {
        sources
            .iter()
            .filter(|s| s.urls.iter().any(|url| url == path))
            .collect()
    } else {
        if path.contains(':') || path.starts_with("//") {
            return Err(Status::Unsupported(
                "unsupported URL scheme or citation form".into(),
            ));
        }
        let target = match resolver.resolve(&ReferenceKind::File(path.into()), from) {
            Resolution::Resolved(target) => target,
            Resolution::Directory { .. } => {
                return Err(Status::Unsupported("citation names a directory".into()));
            }
            Resolution::Missing(reason) | Resolution::MissingFragment(reason) => {
                return Err(Status::Missing(reason));
            }
            Resolution::Ambiguous(targets) => return Err(Status::Ambiguous(targets)),
            Resolution::Unavailable(reason) => return Err(Status::Unavailable(reason)),
        };
        sources.iter().filter(|s| s.target == target).collect()
    };
    let source = match matches.as_slice() {
        [] => return Err(Status::Unavailable("no explicit source capture".into())),
        [source] => *source,
        _ => {
            return Err(Status::Ambiguous(
                matches.iter().map(|s| s.target.clone()).collect(),
            ));
        }
    };
    let identities: Vec<_> = sources
        .iter()
        .filter(|s| s.target == source.target)
        .collect();
    if identities.len() > 1 {
        return Err(Status::Ambiguous(
            identities.iter().map(|s| s.target.clone()).collect(),
        ));
    }
    if !matches!(
        crate::formats::Format::from_path(&source.target.path),
        Some(
            crate::formats::Format::Markdown
                | crate::formats::Format::Mdx
                | crate::formats::Format::Text
        )
    ) {
        return Err(Status::Unsupported(
            "capture must be Markdown, MDX, or text".into(),
        ));
    }
    let span = if fragment.is_empty() {
        0..source.text.len()
    } else {
        let fragment = decode(fragment)?;
        match source.locators.get(&fragment) {
            Some(span) => span.clone(),
            None if source.locators_complete && source.complete => {
                return Err(Status::InvalidLocator(fragment));
            }
            None => {
                return Err(Status::Unavailable(
                    "locator inventory is incomplete".into(),
                ));
            }
        }
    };
    if source.text.get(span.clone()).is_none() || span.is_empty() {
        return Err(Status::Unavailable(
            "empty source or invalid capture locator span".into(),
        ));
    }
    Ok((source, span))
}

fn decode(fragment: &str) -> Result<String, Status> {
    let mut bytes = Vec::new();
    let mut input = fragment.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hex = [input.next(), input.next()];
            let value = hex
                .into_iter()
                .try_fold(0u8, |value, digit| {
                    let digit = char::from(digit?).to_digit(16)?;
                    Some(value * 16 + u8::try_from(digit).ok()?)
                })
                .ok_or_else(|| Status::Unavailable("invalid locator percent escape".into()))?;
            bytes.push(value);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).map_err(|_| Status::Unavailable("locator is not UTF-8".into()))
}
