use super::{Extraction, Format, ImageExtractor, Location, MAX_IMAGE_BYTES};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{Cursor, Read},
};

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL_NS: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";

/// Local DOCX package reader. Extracts referenced PNG/JPEG pictures, including
/// floating pictures, headers, footers, notes, and repeated occurrences.
#[derive(Clone, Copy, Debug, Default)]
pub struct Docx;
impl ImageExtractor for Docx {
    fn extract(&self, bytes: &[u8], format: Format) -> Result<Extraction, String> {
        if format != Format::Docx {
            return Err("DOCX extractor requires DOCX input".into());
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| format!("invalid DOCX ZIP: {e}"))?;
        if archive.len() > 10_000 {
            return Err("DOCX package exceeds 10000 entries".into());
        }
        let mut parts = BTreeMap::new();
        let mut total = 0u64;
        for index in 0..archive.len() {
            let mut file = archive.by_index(index).map_err(|e| e.to_string())?;
            if file.is_dir() {
                continue;
            }
            total = total.checked_add(file.size()).ok_or("DOCX size overflow")?;
            if file.size() > MAX_IMAGE_BYTES as u64 || total > 256 * 1024 * 1024 {
                return Err("DOCX exceeds extraction size limits".into());
            }
            let mut data = Vec::new();
            file.by_ref()
                .take(MAX_IMAGE_BYTES as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.len() > MAX_IMAGE_BYTES {
                return Err("DOCX part exceeds size limit".into());
            }
            if parts
                .insert(file.name().map_err(|e| e.to_string())?.into_owned(), data)
                .is_some()
            {
                return Err("DOCX contains duplicate package part names".into());
            }
        }
        let mut result = Extraction::empty(bytes, "DOCX package relationships");
        let root = relationships(&parts, "", &mut result.errors)?;
        let mut documents = root
            .values()
            .filter(|r| r.kind.ends_with("/officeDocument"));
        let office = documents
            .next()
            .ok_or("DOCX has no main document relationship")?;
        if documents.next().is_some() {
            return Err("DOCX has ambiguous main document relationships".into());
        }
        if office.external {
            return Err("DOCX main document is external".into());
        }
        let main = resolve("", &office.target)?;
        let mut queue = VecDeque::from([(main, "document")]);
        let mut visited = BTreeSet::new();
        while let Some((part, expected)) = queue.pop_front() {
            if !visited.insert((part.clone(), expected)) {
                continue;
            }
            if let Err(error) = extract_part(&parts, &part, expected, &mut queue, &mut result) {
                result.errors.push(format!("{part}: {error}"));
            }
        }
        Ok(result)
    }
}

struct Relationship {
    target: String,
    kind: String,
    external: bool,
}
fn relationships(
    parts: &BTreeMap<String, Vec<u8>>,
    part: &str,
    errors: &mut Vec<String>,
) -> Result<BTreeMap<String, Relationship>, String> {
    let path = if part.is_empty() {
        "_rels/.rels".into()
    } else {
        let (directory, name) = part.rsplit_once('/').unwrap_or(("", part));
        format!(
            "{}{sep}_rels/{name}.rels",
            directory,
            sep = if directory.is_empty() { "" } else { "/" }
        )
    };
    let Some(bytes) = parts.get(&path) else {
        return Ok(BTreeMap::new());
    };
    let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let xml = roxmltree::Document::parse(source).map_err(|e| format!("{path}: {e}"))?;
    if xml.root_element().tag_name().name() != "Relationships" {
        return Err(format!("{path}: invalid relationships root"));
    }
    let mut output = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for node in xml
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        let Some(id) = node.attribute("Id").filter(|id| !id.is_empty()) else {
            errors.push(format!("{path}: relationship missing Id"));
            continue;
        };
        if !seen.insert(id) {
            output.remove(id);
            errors.push(format!("{path}: ambiguous duplicate relationship {id}"));
            continue;
        }
        let (Some(target), Some(kind)) = (node.attribute("Target"), node.attribute("Type")) else {
            errors.push(format!("{path}: relationship {id} missing Target or Type"));
            continue;
        };
        output.insert(
            id.into(),
            Relationship {
                target: target.into(),
                kind: kind.into(),
                external: node.attribute("TargetMode") == Some("External"),
            },
        );
    }
    Ok(output)
}

fn resolve(part: &str, target: &str) -> Result<String, String> {
    if target.contains(['\\', '%', '?', '#', ':']) {
        return Err(format!("unsupported package target: {target}"));
    }
    let base = if target.starts_with('/') {
        ""
    } else {
        part.rsplit_once('/').map_or("", |(dir, _)| dir)
    };
    let combined = format!("{base}/{target}");
    let mut segments = Vec::new();
    for segment in combined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop().ok_or("package target escapes root")?;
            }
            name => segments.push(name),
        }
    }
    if segments.is_empty() {
        return Err("empty package target".into());
    }
    Ok(segments.join("/"))
}

fn extract_part(
    parts: &BTreeMap<String, Vec<u8>>,
    part: &str,
    expected: &str,
    queue: &mut VecDeque<(String, &'static str)>,
    result: &mut Extraction,
) -> Result<(), String> {
    let bytes = parts.get(part).ok_or("referenced XML part is missing")?;
    let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let xml = roxmltree::Document::parse(source).map_err(|e| e.to_string())?;
    let root = xml.root_element().tag_name();
    if root.name() != expected
        || !matches!(
            root.namespace(),
            Some(
                "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                    | "http://purl.oclc.org/ooxml/wordprocessingml/main"
            )
        )
    {
        return Err(format!("expected WordprocessingML {expected} root"));
    }
    let rels = relationships(parts, part, &mut result.errors)?;
    for (rel, child_root) in rels.values().filter_map(|rel| {
        let root = match rel.kind.rsplit('/').next()? {
            "header" => "hdr",
            "footer" => "ftr",
            "footnotes" => "footnotes",
            "endnotes" => "endnotes",
            "comments" => "comments",
            _ => return None,
        };
        Some((rel, root))
    }) {
        if rel.external {
            result.errors.push(format!(
                "{part}: external document part {} was not fetched",
                rel.target
            ));
        } else {
            match resolve(part, &rel.target) {
                Ok(target) => queue.push_back((target, child_root)),
                Err(error) => result.errors.push(format!("{part}: {error}")),
            }
        }
    }
    let mut occurrence = 0u32;
    for node in picture_nodes(&xml, part, &mut result.errors) {
        occurrence += 1;
        let id = ["embed", "id", "link"].into_iter().find_map(|name| {
            node.attribute((REL_NS, name))
                .or_else(|| node.attribute((STRICT_REL_NS, name)))
        });
        let Some(id) = id else {
            result.errors.push(format!(
                "{part}: image occurrence {occurrence} has no relationship"
            ));
            continue;
        };
        let location = Location::Docx {
            part: part.into(),
            relationship: id.into(),
            occurrence,
        };
        let extracted = (|| {
            let rel = rels.get(id).ok_or("missing image relationship")?;
            if rel.external {
                return Err("external image was not fetched".into());
            }
            if !rel.kind.ends_with("/image") {
                return Err("picture relationship does not target an image".into());
            }
            let target = resolve(part, &rel.target)?;
            parts
                .get(&target)
                .ok_or_else(|| format!("missing image part {target}"))
        })();
        match extracted {
            Ok(bytes) => result.push(bytes, location),
            Err(error) => result.errors.push(format!("{location}: {error}")),
        }
    }
    Ok(())
}

const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
fn supported_namespace(namespace: &str) -> bool {
    matches!(
        namespace,
        "http://schemas.openxmlformats.org/drawingml/2006/main"
            | "http://purl.oclc.org/ooxml/drawingml/main"
            | "http://schemas.openxmlformats.org/drawingml/2006/picture"
            | "http://purl.oclc.org/ooxml/drawingml/picture"
            | "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            | "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing"
            | "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            | "http://purl.oclc.org/ooxml/wordprocessingml/main"
            | "urn:schemas-microsoft-com:vml"
    )
}

fn picture_nodes<'a, 'input>(
    xml: &'a roxmltree::Document<'input>,
    part: &str,
    errors: &mut Vec<String>,
) -> Vec<roxmltree::Node<'a, 'input>> {
    let mut pending = vec![xml.root_element()];
    let mut pictures = Vec::new();
    while let Some(node) = pending.pop() {
        if node.has_tag_name((MC_NS, "AlternateContent")) {
            let choice = node
                .children()
                .find(|child| {
                    child.has_tag_name((MC_NS, "Choice"))
                        && child.attribute("Requires").is_some_and(|requires| {
                            !requires.trim().is_empty()
                                && requires.split_whitespace().all(|prefix| {
                                    child
                                        .lookup_namespace_uri(Some(prefix))
                                        .is_some_and(supported_namespace)
                                })
                        })
                })
                .or_else(|| {
                    node.children()
                        .find(|child| child.has_tag_name((MC_NS, "Fallback")))
                });
            if let Some(choice) = choice {
                pending.extend(choice.children().rev());
            } else {
                errors.push(format!("{part}: no supported AlternateContent branch"));
            }
            continue;
        }
        pending.extend(node.children().rev());
        if node.has_tag_name((
            "http://schemas.openxmlformats.org/drawingml/2006/main",
            "blip",
        )) || node.has_tag_name(("http://purl.oclc.org/ooxml/drawingml/main", "blip"))
            || node.has_tag_name(("urn:schemas-microsoft-com:vml", "imagedata"))
        {
            pictures.push(node);
        }
    }
    pictures
}
