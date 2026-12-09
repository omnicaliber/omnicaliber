//! Local stdio Language Server Protocol server for in-editor diagnostics
//! (ADR 0027).
//!
//! An editor spawns `omnicaliber server` and speaks JSON-RPC over the pipe.
//! The server holds each open buffer in memory, answers pull diagnostics
//! (`textDocument/diagnostic`, protocol 3.17) against the live buffer, and
//! offers the shipped fixes as quick-fix code actions. It is a resident host
//! over the built analysis core, like watch mode and the MCP server: it adds a
//! change feed and a transport, not rules. It runs deterministic rules only and
//! makes no remote model call, so an editing session cannot spend.
//!
//! The one correctness detail that cannot be retrofitted is position encoding:
//! LSP columns are code units in a negotiated encoding (UTF-16 by default), not
//! source bytes. [`LineIndex`] is the single layer that converts the linter's
//! UTF-8 byte spans to and from wire positions; no finding or fix reaches the
//! wire as a raw byte column.
//!
//! stdout carries the JSON-RPC protocol, so nothing here writes to it:
//! operational messages go to standard error.
// `lsp_types::Uri` is a parsed-string newtype we only ever use as an immutable
// map key, and the `WorkspaceEdit.changes` map type is dictated by `lsp-types`;
// the `mutable_key_type` heuristic is a false positive for it here.
#![allow(clippy::mutable_key_type, reason = "Uri keys are immutable in use")]
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lsp_server::{Connection, ErrorCode, Message, Notification, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Exit, Notification as _,
};
use lsp_types::request::{CodeActionRequest, DocumentDiagnosticRequest, Request as _};
use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOptions, CodeActionOrCommand, CodeActionParams,
    CodeActionProviderCapability, CodeActionResponse, Diagnostic, DiagnosticOptions,
    DiagnosticServerCapabilities, DiagnosticSeverity, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DocumentDiagnosticParams,
    DocumentDiagnosticReport, DocumentDiagnosticReportResult, FullDocumentDiagnosticReport,
    InitializeParams, InitializeResult, NumberOrString, Position, PositionEncodingKind, Range,
    RelatedFullDocumentDiagnosticReport, ServerCapabilities, ServerInfo,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Uri, WorkDoneProgressOptions,
    WorkspaceEdit,
};

use omnicaliber_core::Severity;
use omnicaliber_core::execution::fix::FixSafety;

/// Server name, used for `serverInfo`, the diagnostic `source`, and the pull
/// diagnostics identifier.
const SERVER_NAME: &str = "omnicaliber";

/// Options for the `server` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    /// Workspace root for discovering configuration and resolving path-scoped
    /// overrides; defaults to the current directory.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
}

/// Serve the stdio LSP server until the client shuts it down or closes the pipe.
pub(crate) async fn run(options: Options) -> Result<u8, String> {
    // Enter the workspace root so config discovery and the lint runner's internal
    // `current_dir()` agree on one directory, matching the MCP server (ADR 0017).
    if let Some(root) = &options.root {
        std::env::set_current_dir(root)
            .map_err(|error| format!("cannot enter workspace root {}: {error}", root.display()))?;
    }
    let workspace_root = std::env::current_dir().map_err(|error| error.to_string())?;
    // `lsp-server` drives a synchronous, blocking event loop. Run it off the
    // CLI's async runtime on a dedicated blocking thread with its own runtime for
    // the deterministic lint calls, so request ordering stays the loop's own
    // responsibility and the CLI runtime is never driven from two threads.
    tokio::task::spawn_blocking(move || serve(&workspace_root))
        .await
        .map_err(|error| format!("LSP server thread failed: {error}"))?
}

/// Run the blocking connection: handshake, event loop, and a clean IO-thread
/// join so stdio flushes even when the loop ends with an error.
fn serve(workspace_root: &Path) -> Result<u8, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start lint runtime: {error}"))?;
    let (connection, io_threads) = Connection::stdio();
    let encoding = initialize(&connection)?;
    let loop_result = main_loop(&connection, &runtime, workspace_root, encoding);
    // Drop the connection before joining: closing its channels lets the stdio
    // reader and writer threads exit, so the join completes rather than blocks.
    drop(connection);
    let join_result = io_threads
        .join()
        .map_err(|error| format!("LSP IO threads failed: {error}"));
    loop_result?;
    join_result?;
    Ok(0)
}

/// Perform the `initialize` handshake, negotiating the position encoding from
/// the client's capabilities, and return the encoding to use for the session.
fn initialize(connection: &Connection) -> Result<Encoding, String> {
    let (id, params) = connection
        .initialize_start()
        .map_err(|error| error.to_string())?;
    let params: InitializeParams =
        serde_json::from_value(params).map_err(|error| error.to_string())?;
    let (kind, encoding) = negotiate(&params);
    let result = InitializeResult {
        capabilities: server_capabilities(kind),
        server_info: Some(ServerInfo {
            name: SERVER_NAME.to_owned(),
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        }),
    };
    connection
        .initialize_finish(
            id,
            serde_json::to_value(result).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
    Ok(encoding)
}

/// Choose the position encoding from the client's offer. Prefer `utf-8` (no
/// conversion from our byte spans), then `utf-16`, then `utf-32`. Fall back to
/// `utf-16`, which every client must support, when the client lists none or only
/// an encoding we do not implement (ADR 0027).
fn negotiate(params: &InitializeParams) -> (PositionEncodingKind, Encoding) {
    let offered = params
        .capabilities
        .general
        .as_ref()
        .and_then(|general| general.position_encodings.as_ref());
    let lists = |kind: &PositionEncodingKind| offered.is_some_and(|kinds| kinds.contains(kind));
    if lists(&PositionEncodingKind::UTF8) {
        (PositionEncodingKind::UTF8, Encoding::Utf8)
    } else if lists(&PositionEncodingKind::UTF32) && !lists(&PositionEncodingKind::UTF16) {
        (PositionEncodingKind::UTF32, Encoding::Utf32)
    } else {
        (PositionEncodingKind::UTF16, Encoding::Utf16)
    }
}

/// Advertise full-document sync, pull diagnostics, and quick-fix code actions.
fn server_capabilities(encoding: PositionEncodingKind) -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(encoding),
        text_document_sync: Some(TextDocumentSyncCapability::Kind(TextDocumentSyncKind::FULL)),
        diagnostic_provider: Some(DiagnosticServerCapabilities::Options(DiagnosticOptions {
            identifier: Some(SERVER_NAME.to_owned()),
            // A prose linter has no cross-file diagnostic dependencies.
            inter_file_dependencies: false,
            workspace_diagnostics: false,
            work_done_progress_options: WorkDoneProgressOptions::default(),
        })),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
            work_done_progress_options: WorkDoneProgressOptions::default(),
            resolve_provider: Some(false),
        })),
        ..ServerCapabilities::default()
    }
}

/// The blocking receive loop. Requests are answered in receive order; shutdown
/// ends the loop. Notifications mutate the document cache.
fn main_loop(
    connection: &Connection,
    runtime: &tokio::runtime::Runtime,
    workspace_root: &Path,
    encoding: Encoding,
) -> Result<(), String> {
    let mut documents: HashMap<Uri, String> = HashMap::new();
    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection
                    .handle_shutdown(&request)
                    .map_err(|error| error.to_string())?
                {
                    return Ok(());
                }
                let response =
                    handle_request(request, &documents, runtime, workspace_root, encoding);
                connection
                    .sender
                    .send(Message::Response(response))
                    .map_err(|error| error.to_string())?;
            }
            Message::Notification(notification) if notification.method == Exit::METHOD => {
                // Honor a bare `exit` (no prior `shutdown`) by ending the loop,
                // rather than relying on the client to close the pipe.
                return Ok(());
            }
            Message::Notification(notification) => {
                apply_notification(&notification, &mut documents);
            }
            Message::Response(_) => {}
        }
    }
    Ok(())
}

/// Route a request to its handler, or report an unsupported method rather than
/// leave the client waiting.
fn handle_request(
    request: lsp_server::Request,
    documents: &HashMap<Uri, String>,
    runtime: &tokio::runtime::Runtime,
    workspace_root: &Path,
    encoding: Encoding,
) -> Response {
    match request.method.as_str() {
        DocumentDiagnosticRequest::METHOD => {
            diagnostic_response(request, documents, runtime, workspace_root, encoding)
        }
        CodeActionRequest::METHOD => {
            code_action_response(request, documents, runtime, workspace_root, encoding)
        }
        other => Response::new_err(
            request.id,
            ErrorCode::MethodNotFound as i32,
            format!("unsupported method: {other}"),
        ),
    }
}

/// Answer `textDocument/diagnostic` with a full report for the current buffer.
/// A document not in the cache yields an empty report rather than an error.
fn diagnostic_response(
    request: lsp_server::Request,
    documents: &HashMap<Uri, String>,
    runtime: &tokio::runtime::Runtime,
    workspace_root: &Path,
    encoding: Encoding,
) -> Response {
    let id = request.id.clone();
    let params: DocumentDiagnosticParams = match request.extract(DocumentDiagnosticRequest::METHOD)
    {
        Ok((_, params)) => params,
        Err(_) => {
            return Response::new_err(
                id,
                ErrorCode::InvalidParams as i32,
                "invalid params for textDocument/diagnostic".to_owned(),
            );
        }
    };
    let items = match documents.get(&params.text_document.uri) {
        Some(text) => diagnostics_for(
            runtime,
            workspace_root,
            &params.text_document.uri,
            text,
            encoding,
        ),
        None => Vec::new(),
    };
    let report = DocumentDiagnosticReportResult::Report(DocumentDiagnosticReport::Full(
        RelatedFullDocumentDiagnosticReport {
            related_documents: None,
            full_document_diagnostic_report: FullDocumentDiagnosticReport {
                result_id: None,
                items,
            },
        },
    ));
    Response::new_ok(id, report)
}

/// Lint the buffer and map its findings to diagnostics. A lint failure, or any
/// per-file error, is surfaced as a whole-document diagnostic so a malformed
/// buffer is visible in the editor rather than silently clean.
fn diagnostics_for(
    runtime: &tokio::runtime::Runtime,
    workspace_root: &Path,
    uri: &Uri,
    text: &str,
    encoding: Encoding,
) -> Vec<Diagnostic> {
    let path = uri_to_path(uri, workspace_root);
    let (findings, errors) =
        match runtime.block_on(crate::run_buffer_lint(workspace_root, &path, text, &[])) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("{SERVER_NAME}: {}: {error}", path.display());
                return vec![whole_document_error(&error)];
            }
        };
    let index = LineIndex::new(text, encoding);
    let mut diagnostics = Vec::with_capacity(findings.len() + errors.len());
    for error in &errors {
        eprintln!("{SERVER_NAME}: {}: {error}", path.display());
        diagnostics.push(whole_document_error(error));
    }
    for finding in &findings {
        diagnostics.push(diagnostic(&index, finding));
    }
    diagnostics
}

/// Answer `textDocument/codeAction` with quick-fixes for findings whose span
/// intersects the requested range and that carry an applicable fix.
fn code_action_response(
    request: lsp_server::Request,
    documents: &HashMap<Uri, String>,
    runtime: &tokio::runtime::Runtime,
    workspace_root: &Path,
    encoding: Encoding,
) -> Response {
    let id = request.id.clone();
    let params: CodeActionParams = match request.extract(CodeActionRequest::METHOD) {
        Ok((_, params)) => params,
        Err(_) => {
            return Response::new_err(
                id,
                ErrorCode::InvalidParams as i32,
                "invalid params for textDocument/codeAction".to_owned(),
            );
        }
    };
    let uri = params.text_document.uri;
    let Some(text) = documents.get(&uri) else {
        return Response::new_ok(id, CodeActionResponse::new());
    };
    let path = uri_to_path(&uri, workspace_root);
    let (findings, _errors) =
        match runtime.block_on(crate::run_buffer_lint(workspace_root, &path, text, &[])) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("{SERVER_NAME}: {}: {error}", path.display());
                return Response::new_ok(id, CodeActionResponse::new());
            }
        };
    let index = LineIndex::new(text, encoding);
    let selection_start = index.offset(params.range.start);
    let selection_end = index.offset(params.range.end);
    let mut actions = CodeActionResponse::new();
    for finding in &findings {
        let Some(fix) = finding.fix.as_ref() else {
            continue;
        };
        // A display-tier fix is shown but never applied, so it is not a quick-fix.
        if fix.safety == FixSafety::Display {
            continue;
        }
        // Offer the fix when the finding touches the requested range (inclusive,
        // so a cursor at either boundary still matches).
        if finding.span.start > selection_end || finding.span.end < selection_start {
            continue;
        }
        actions.push(CodeActionOrCommand::CodeAction(code_action(
            &uri, &index, finding, fix,
        )));
    }
    Response::new_ok(id, actions)
}

/// Build one quick-fix code action from a finding's fix, carrying the diagnostic
/// it resolves. A safe fix is preferred; an unsafe fix is offered but not auto
/// applied and is labeled as such.
fn code_action(
    uri: &Uri,
    index: &LineIndex,
    finding: &crate::LspFinding,
    fix: &crate::LspFix,
) -> CodeAction {
    let edits = fix
        .edits
        .iter()
        .map(|edit| TextEdit {
            range: index.range(&edit.span),
            new_text: edit.replacement.clone(),
        })
        .collect();
    let mut changes = HashMap::new();
    changes.insert(uri.clone(), edits);
    let is_unsafe = fix.safety == FixSafety::Unsafe;
    let title = if is_unsafe {
        format!("Apply unsafe fix for {}", finding.rule_id)
    } else {
        format!("Fix {}", finding.rule_id)
    };
    CodeAction {
        title,
        kind: Some(CodeActionKind::QUICKFIX),
        diagnostics: Some(vec![diagnostic(index, finding)]),
        edit: Some(WorkspaceEdit {
            changes: Some(changes),
            document_changes: None,
            change_annotations: None,
        }),
        command: None,
        is_preferred: Some(!is_unsafe),
        disabled: None,
        data: None,
    }
}

/// Map one finding to an LSP diagnostic, converting its byte span through the
/// line index and appending a model confidence to the message when present,
/// matching the CLI text diagnostic.
fn diagnostic(index: &LineIndex, finding: &crate::LspFinding) -> Diagnostic {
    let message = match finding.confidence {
        Some(confidence) => format!("{} (confidence {confidence:.2})", finding.message),
        None => finding.message.clone(),
    };
    Diagnostic {
        range: index.range(&finding.span),
        severity: Some(severity(finding.severity)),
        code: Some(NumberOrString::String(finding.rule_id.clone())),
        code_description: None,
        source: Some(SERVER_NAME.to_owned()),
        message,
        related_information: None,
        tags: None,
        data: None,
    }
}

/// A whole-document error diagnostic for an input or parse failure, placed at the
/// document start so the editor shows it rather than an empty buffer.
fn whole_document_error(message: &str) -> Diagnostic {
    let start = Position {
        line: 0,
        character: 0,
    };
    Diagnostic {
        range: Range { start, end: start },
        severity: Some(DiagnosticSeverity::ERROR),
        code: None,
        code_description: None,
        source: Some(SERVER_NAME.to_owned()),
        message: message.to_owned(),
        related_information: None,
        tags: None,
        data: None,
    }
}

/// Map the resolved display severity to the LSP severity.
fn severity(value: Severity) -> DiagnosticSeverity {
    match value {
        Severity::Error => DiagnosticSeverity::ERROR,
        Severity::Warning => DiagnosticSeverity::WARNING,
        Severity::Info => DiagnosticSeverity::INFORMATION,
    }
}

/// Apply a document-lifecycle notification to the in-memory buffer cache. A
/// malformed notification is ignored rather than crashing the session.
fn apply_notification(notification: &Notification, documents: &mut HashMap<Uri, String>) {
    match notification.method.as_str() {
        DidOpenTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidOpenTextDocumentParams>(notification.params.clone())
            {
                documents.insert(params.text_document.uri, params.text_document.text);
            }
        }
        DidChangeTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidChangeTextDocumentParams>(notification.params.clone())
            {
                // Full-document sync: the last content change carries the whole
                // buffer, so it replaces the cached text.
                if let Some(change) = params.content_changes.into_iter().next_back() {
                    documents.insert(params.text_document.uri, change.text);
                }
            }
        }
        DidCloseTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidCloseTextDocumentParams>(notification.params.clone())
            {
                documents.remove(&params.text_document.uri);
            }
        }
        _ => {}
    }
}

/// Position-encoding selected on `initialize`. A wire column counts code units
/// in this encoding from the start of the line.
#[derive(Clone, Copy)]
enum Encoding {
    /// UTF-8 code units (bytes): no conversion from our internal spans.
    Utf8,
    /// UTF-16 code units: the protocol default.
    Utf16,
    /// UTF-32 code units (Unicode scalar values).
    Utf32,
}

impl Encoding {
    /// Code units one character contributes to a column in this encoding.
    fn units(self, ch: char) -> usize {
        match self {
            Self::Utf8 => ch.len_utf8(),
            Self::Utf16 => ch.len_utf16(),
            Self::Utf32 => 1,
        }
    }
}

/// The single layer that converts between the linter's UTF-8 byte offsets and
/// wire positions in the negotiated encoding (ADR 0027). Built once per lint
/// over the buffer text.
struct LineIndex<'a> {
    text: &'a str,
    /// Byte offset of each line's first character; `line_starts[0]` is always 0.
    line_starts: Vec<usize>,
    encoding: Encoding,
}

impl<'a> LineIndex<'a> {
    /// Index a buffer for the given encoding.
    fn new(text: &'a str, encoding: Encoding) -> Self {
        let mut line_starts = vec![0usize];
        for (offset, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                line_starts.push(offset + 1);
            }
        }
        Self {
            text,
            line_starts,
            encoding,
        }
    }

    /// Convert a UTF-8 byte offset to a wire position. Offsets past the end, or
    /// off a character boundary, are clamped to a valid position.
    fn position(&self, byte_offset: usize) -> Position {
        let offset = floor_char_boundary(self.text, byte_offset.min(self.text.len()));
        let line = self
            .line_starts
            .partition_point(|&start| start <= offset)
            .saturating_sub(1);
        let line_start = self.line_starts.get(line).copied().unwrap_or(0);
        let column: usize = self.text[line_start..offset]
            .chars()
            .map(|ch| self.encoding.units(ch))
            .sum();
        Position {
            line: as_u32(line),
            character: as_u32(column),
        }
    }

    /// Convert a byte span to a wire range.
    fn range(&self, span: &std::ops::Range<usize>) -> Range {
        Range {
            start: self.position(span.start),
            end: self.position(span.end),
        }
    }

    /// Convert a wire position back to a UTF-8 byte offset, for comparing a
    /// client's requested range against finding spans. A position past the line
    /// clamps to the line end.
    fn offset(&self, position: Position) -> usize {
        let line = position.line as usize;
        let Some(&line_start) = self.line_starts.get(line) else {
            return self.text.len();
        };
        let line_end = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.text.len());
        let target = position.character as usize;
        let mut units = 0usize;
        for (index, ch) in self.text[line_start..line_end].char_indices() {
            if units >= target {
                return line_start + index;
            }
            units += self.encoding.units(ch);
        }
        line_end
    }
}

/// Clamp a byte index down to the nearest character boundary at or below it.
fn floor_char_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// Saturating `usize` to `u32` for wire line and column counts; documents large
/// enough to overflow a `u32` do not occur.
fn as_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Resolve a document URI to a filesystem path for format detection and
/// path-scoped configuration. A `file://` URI is percent-decoded to its path; a
/// non-file URI (for example an untitled buffer) resolves its last segment under
/// the workspace root so an extension is still available. Assumes POSIX
/// `file://` paths; a Windows drive-letter URI is not special-cased.
fn uri_to_path(uri: &Uri, workspace_root: &Path) -> PathBuf {
    let text = uri.as_str();
    if let Some(rest) = text.strip_prefix("file://") {
        // Skip an optional authority; for local files it is empty, so the path
        // begins at the first '/'.
        let path = match rest.find('/') {
            Some(index) => &rest[index..],
            None => rest,
        };
        return PathBuf::from(percent_decode(path));
    }
    let name = text.rsplit(['/', ':']).next().unwrap_or(text);
    workspace_root.join(percent_decode(name))
}

/// Decode `%XX` escapes in a URI path component to raw bytes, then to a lossy
/// UTF-8 string. Non-escape bytes pass through unchanged.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push(high * 16 + low);
            index += 3;
            continue;
        }
        out.push(byte);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Value of one hexadecimal digit, or `None` for a non-hex byte.
fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::{Encoding, LineIndex, percent_decode, uri_to_path};
    use lsp_types::{Position, Uri};
    use std::path::Path;
    use std::str::FromStr;

    // "ä" is two UTF-8 bytes but one UTF-16 code unit, so the column after it
    // differs by encoding. This is the bug the one-layer conversion prevents.
    const SAMPLE: &str = "ä = 1\nx";

    #[test]
    fn utf16_column_counts_code_units_not_bytes() {
        let index = LineIndex::new(SAMPLE, Encoding::Utf16);
        // Byte offset 2 is just after the two-byte 'ä': one UTF-16 unit in.
        assert_eq!(
            index.position(2),
            Position {
                line: 0,
                character: 1
            }
        );
    }

    #[test]
    fn utf8_column_counts_bytes() {
        let index = LineIndex::new(SAMPLE, Encoding::Utf8);
        assert_eq!(
            index.position(2),
            Position {
                line: 0,
                character: 2
            }
        );
    }

    #[test]
    fn positions_cross_line_boundaries() {
        let index = LineIndex::new(SAMPLE, Encoding::Utf16);
        // End of buffer is the single character on the second line.
        assert_eq!(
            index.position(SAMPLE.len()),
            Position {
                line: 1,
                character: 1
            }
        );
    }

    #[test]
    fn offset_inverts_position() {
        let index = LineIndex::new(SAMPLE, Encoding::Utf16);
        let offset = index.offset(Position {
            line: 0,
            character: 1,
        });
        assert_eq!(offset, 2);
    }

    #[test]
    fn offset_past_line_clamps_to_line_end() {
        let index = LineIndex::new(SAMPLE, Encoding::Utf16);
        // A column beyond the first line's content clamps to the newline.
        let offset = index.offset(Position {
            line: 0,
            character: 99,
        });
        assert_eq!(offset, SAMPLE.find('\n').unwrap() + 1);
    }

    #[test]
    fn file_uri_decodes_to_path() {
        let uri = Uri::from_str("file:///tmp/a%20b.md").unwrap();
        assert_eq!(
            uri_to_path(&uri, Path::new("/ws")),
            Path::new("/tmp/a b.md")
        );
    }

    #[test]
    fn non_file_uri_resolves_under_workspace_root() {
        let uri = Uri::from_str("untitled:Untitled-1.md").unwrap();
        assert_eq!(
            uri_to_path(&uri, Path::new("/ws")),
            Path::new("/ws/Untitled-1.md")
        );
    }

    #[test]
    fn percent_decode_passes_plain_text_through() {
        assert_eq!(percent_decode("plain.md"), "plain.md");
        assert_eq!(percent_decode("a%2Fb"), "a/b");
    }

    // Drive the real event loop over an in-memory connection: initialize, open a
    // buffer with an em-dash (which the default rule set flags), pull
    // diagnostics, and shut down. Proves the whole path from transport through
    // the buffer lint and encoding, not just the helpers above.
    #[test]
    fn serves_pull_diagnostics_end_to_end() {
        use lsp_server::{
            Connection, Message, Notification as WireNotification, Request as WireRequest,
            RequestId,
        };
        use serde_json::json;

        // The first-party rule evaluators are registered by the composition root;
        // a test must install them itself (ADR 0025). Idempotent, so safe here.

        let (server, client) = Connection::memory();
        let root = std::env::temp_dir();
        let uri = format!("file://{}", root.join("lsp_probe.md").display());

        let server_root = root.clone();
        let handle = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let encoding = super::initialize(&server).unwrap();
            super::main_loop(&server, &runtime, &server_root, encoding).unwrap();
            drop(server);
        });

        let send_request = |id: i32, method: &str, params: serde_json::Value| {
            client
                .sender
                .send(Message::Request(WireRequest::new(
                    RequestId::from(id),
                    method.to_owned(),
                    params,
                )))
                .unwrap();
        };
        let send_notification = |method: &str, params: serde_json::Value| {
            client
                .sender
                .send(Message::Notification(WireNotification::new(
                    method.to_owned(),
                    params,
                )))
                .unwrap();
        };

        // Handshake: the client must send `initialized` after the init response.
        send_request(1, "initialize", json!({ "capabilities": {} }));
        assert!(matches!(
            client.receiver.recv().unwrap(),
            Message::Response(_)
        ));
        send_notification("initialized", json!({}));

        send_notification(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": uri, "languageId": "markdown", "version": 1, "text": "a \u{2014} b\n"
            }}),
        );

        send_request(
            2,
            "textDocument/diagnostic",
            json!({ "textDocument": { "uri": uri } }),
        );
        let Message::Response(response) = client.receiver.recv().unwrap() else {
            panic!("expected a diagnostic response");
        };
        let result = response.response_result.unwrap();
        let items = result["items"].as_array().unwrap();
        assert!(
            items.iter().any(|item| {
                item["code"] == json!("omnicaliber/no-em-dash")
                    && item["source"] == json!("omnicaliber")
            }),
            "expected an omnicaliber/no-em-dash diagnostic from omnicaliber: {result}"
        );

        // Shutdown ends the loop; the server replies before returning.
        send_request(3, "shutdown", json!(null));
        assert!(matches!(
            client.receiver.recv().unwrap(),
            Message::Response(_)
        ));
        send_notification("exit", json!(null));
        handle.join().unwrap();
    }

    // A bare `exit` (no preceding `shutdown`) must end the loop on its own, not
    // hang until the pipe closes. The thread join completing proves it returned.
    #[test]
    fn bare_exit_notification_ends_the_loop() {
        use lsp_server::{Connection, Message, Notification as WireNotification};
        use serde_json::json;

        let (server, client) = Connection::memory();
        let root = std::env::temp_dir();
        let handle = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            super::main_loop(&server, &runtime, &root, super::Encoding::Utf16).unwrap();
            drop(server);
        });
        client
            .sender
            .send(Message::Notification(WireNotification::new(
                "exit".to_owned(),
                json!(null),
            )))
            .unwrap();
        handle.join().unwrap();
    }
}
