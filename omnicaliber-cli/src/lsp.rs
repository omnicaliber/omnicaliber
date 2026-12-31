//! Local stdio Language Server Protocol server for in-editor diagnostics
//! (ADR 0027).
//!
//! An editor spawns `omnicaliber server` and speaks JSON-RPC over the pipe.
//! The server holds each open buffer in memory, answers pull diagnostics
//! (`textDocument/diagnostic`, protocol 3.17) against the live buffer, and
//! offers the shipped fixes as quick-fix code actions. It is a resident host
//! over the built analysis core, like watch mode and the MCP server: it adds a
//! change feed and a transport, not rules. It makes no model call, so an editing
//! session cannot spend.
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
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use lsp_server::{Connection, ErrorCode, Message, Notification, RequestId, Response};
use lsp_types::notification::{
    Cancel, DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Exit,
    Notification as _, ShowMessage,
};
use lsp_types::request::{
    CodeActionRequest, DocumentDiagnosticRequest, Request as _, Shutdown,
    WorkspaceDiagnosticRefresh,
};
use lsp_types::{
    CancelParams, CodeAction, CodeActionKind, CodeActionOptions, CodeActionOrCommand,
    CodeActionParams, CodeActionProviderCapability, CodeActionResponse, CodeDescription,
    Diagnostic, DiagnosticOptions, DiagnosticServerCapabilities, DiagnosticSeverity,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DocumentDiagnosticParams, DocumentDiagnosticReport, DocumentDiagnosticReportResult,
    FullDocumentDiagnosticReport, InitializeParams, InitializeResult, MessageType, NumberOrString,
    Position, PositionEncodingKind, Range, RelatedFullDocumentDiagnosticReport, ServerCapabilities,
    ServerInfo, ShowMessageParams, TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Uri,
    WorkDoneProgressOptions, WorkspaceEdit,
};

use omnicaliber_core::Severity;
use omnicaliber_core::cancellation::Cancellation;
use omnicaliber_core::execution::fix::FixSafety;

use crate::server_context::{BufferReport, BufferRequest, TrustedFolders};

mod running;

/// Documents checked at once. Each check can start one process per plugin rule.
const CONCURRENT_CHECKS: usize = 4;

/// Server name, used for `serverInfo`, the diagnostic `source`, and the pull
/// diagnostics identifier.
const SERVER_NAME: &str = "omnicaliber";

/// Options for the `server` subcommand.
#[derive(clap::Args)]
pub(crate) struct Options {
    /// Workspace root, where the search for configuration starts; defaults to the
    /// current directory.
    #[arg(long, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Run programs that a configuration names, such as a plugin rule, when the
    /// configuration is in this folder or below it. Repeatable; needs an
    /// absolute path. Without it, the server shows one warning that names the
    /// rules that can't run.
    ///
    /// Anyone who can edit files in the folder can then run programs with your
    /// permissions. It covers every repository below the folder, including ones
    /// cloned later. A repository may ship editor settings that already set this
    /// option, so check the command that your editor runs.
    #[arg(long = "allow-config-commands", value_name = "DIR")]
    allow_config_commands: Vec<PathBuf>,
}

/// What every request of one session shares.
struct Session {
    connection: Connection,
    workspace_root: PathBuf,
    trusted: TrustedFolders,
    encoding: Encoding,
    running: running::Running,
    blocked: Mutex<Announced>,
    unserved: Mutex<Announced>,
    checks: tokio::sync::Semaphore,
}

/// Open documents by URI. A request keeps the copy that it started with.
type Documents = Arc<HashMap<Uri, String>>;

/// Rules that didn't run for one cause, and the ones a warning has covered.
#[derive(Default)]
struct Announced {
    by_document: HashMap<Uri, BTreeSet<String>>,
    announced: BTreeSet<String>,
}

impl Announced {
    /// Record the rules that didn't run on one document. Returns them, for a
    /// warning, when one of them ran on every document until now.
    fn update(&mut self, uri: &Uri, rules: BTreeSet<String>) -> Option<String> {
        let names = rules.iter().cloned().collect::<Vec<_>>().join(", ");
        self.by_document.insert(uri.clone(), rules);
        let all: BTreeSet<String> = self.by_document.values().flatten().cloned().collect();
        let warn = !all.is_subset(&self.announced);
        self.announced = all;
        warn.then_some(names)
    }
}

/// Serve the stdio LSP server until the client shuts it down or closes the pipe.
pub(crate) async fn run(options: Options) -> Result<u8, String> {
    let workspace_root = crate::server_context::Workspace::load(options.root.as_deref())?.root;
    let trusted = TrustedFolders::new(&options.allow_config_commands, &workspace_root)?;
    // `lsp-server` drives a synchronous, blocking event loop. Run it off the
    // CLI's async runtime on a dedicated blocking thread with its own runtime for
    // the deterministic lint calls, so request ordering stays the loop's own
    // responsibility and the CLI runtime is never driven from two threads.
    tokio::task::spawn_blocking(move || serve(workspace_root, trusted))
        .await
        .map_err(|error| format!("LSP server thread failed: {error}"))?
}

/// Run the blocking connection: handshake, event loop, and a clean IO-thread
/// join so stdio flushes even when the loop ends with an error.
fn serve(workspace_root: PathBuf, trusted: TrustedFolders) -> Result<u8, String> {
    let (connection, io_threads) = Connection::stdio();
    let served = serve_connection(connection, workspace_root, trusted);
    let join_result = io_threads
        .join()
        .map_err(|error| format!("LSP IO threads failed: {error}"));
    served?;
    join_result?;
    Ok(0)
}

/// Serve one connection, and drop it: closing its channels lets the stdio
/// reader and writer threads exit, so joining them completes.
fn serve_connection(
    connection: Connection,
    workspace_root: PathBuf,
    trusted: TrustedFolders,
) -> Result<(), String> {
    let (encoding, refresh) = initialize(&connection)?;
    let session = Arc::new(Session {
        connection,
        workspace_root,
        trusted,
        encoding,
        running: running::Running::default(),
        blocked: Mutex::default(),
        unserved: Mutex::default(),
        checks: tokio::sync::Semaphore::new(CONCURRENT_CHECKS),
    });
    let mut requests = Vec::new();
    let loop_result = main_loop(&session, &mut requests, refresh);
    stop_requests(&session, &mut requests);
    loop_result
}

/// Cancel the requests being answered, and wait until each has responded.
fn stop_requests(session: &Session, requests: &mut Vec<JoinHandle<()>>) {
    session.running.cancel_all();
    for request in requests.drain(..) {
        // A thread that panicked has already reported the failure.
        let _ = request.join();
    }
}

/// Perform the `initialize` handshake, negotiating the position encoding from
/// the client's capabilities. Returns the encoding to use for the session and
/// whether the client accepts `workspace/diagnostic/refresh`.
fn initialize(connection: &Connection) -> Result<(Encoding, bool), String> {
    let (id, params) = connection
        .initialize_start()
        .map_err(|error| error.to_string())?;
    // `lsp-types` spells this capability `diagnostic`, but the protocol and
    // clients spell it `diagnostics`, so read it before parsing.
    let refresh = params
        .pointer("/capabilities/workspace/diagnostics/refreshSupport")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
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
    Ok((encoding, refresh))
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
            // `omnicaliber/sync` compares a file with the files it links, so
            // editing one buffer can change another's diagnostics (ADR 0052).
            inter_file_dependencies: true,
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

/// The blocking receive loop. Requests run beside it, so an edit or a
/// cancellation reaches the work it stops. Shutdown ends the loop.
/// Notifications mutate the document cache.
fn main_loop(
    session: &Arc<Session>,
    requests: &mut Vec<JoinHandle<()>>,
    refresh: bool,
) -> Result<(), String> {
    let mut documents = Documents::default();
    let mut refreshes = 0_i32;
    for message in &session.connection.receiver {
        match message {
            Message::Request(request) => {
                if request.method == Shutdown::METHOD {
                    stop_requests(session, requests);
                }
                if session
                    .connection
                    .handle_shutdown(&request)
                    .map_err(|error| error.to_string())?
                {
                    return Ok(());
                }
                requests.retain(|request| !request.is_finished());
                requests.extend(start_request(session, request, &documents)?);
            }
            Message::Notification(notification) if notification.method == Exit::METHOD => {
                // Honor a bare `exit` (no prior `shutdown`) by ending the loop,
                // rather than relying on the client to close the pipe.
                return Ok(());
            }
            Message::Notification(notification) if notification.method == Cancel::METHOD => {
                if let Ok(params) = serde_json::from_value::<CancelParams>(notification.params) {
                    session.running.cancel(&match params.id {
                        NumberOrString::Number(id) => RequestId::from(id),
                        NumberOrString::String(id) => RequestId::from(id),
                    });
                }
            }
            Message::Notification(notification) => {
                let Some(uri) = apply_notification(&notification, Arc::make_mut(&mut documents))
                else {
                    continue;
                };
                session.running.edited(&uri);
                if refresh && session.others_read(&uri) {
                    refreshes += 1;
                    session.send(Message::Request(lsp_server::Request::new(
                        format!("refresh-{refreshes}").into(),
                        WorkspaceDiagnosticRefresh::METHOD.to_owned(),
                        serde_json::Value::Null,
                    )))?;
                }
            }
            Message::Response(_) => {}
        }
    }
    Ok(())
}

/// Start answering a request, or report an unsupported method rather than leave
/// the client waiting. Lint is CPU-bound, so each request runs on a thread.
fn start_request(
    session: &Arc<Session>,
    request: lsp_server::Request,
    documents: &Documents,
) -> Result<Option<JoinHandle<()>>, String> {
    let id = request.id.clone();
    let parsed = match request.method.as_str() {
        DocumentDiagnosticRequest::METHOD => {
            serde_json::from_value::<DocumentDiagnosticParams>(request.params)
                .map(|params| Query::Diagnostics(params.text_document.uri))
        }
        CodeActionRequest::METHOD => serde_json::from_value::<CodeActionParams>(request.params)
            .map(|params| Query::Actions(params.text_document.uri, params.range)),
        other => {
            let error = format!("unsupported method: {other}");
            let code = ErrorCode::MethodNotFound as i32;
            session.send(Message::Response(Response::new_err(id, code, error)))?;
            return Ok(None);
        }
    };
    let Ok(query) = parsed else {
        let error = format!("invalid params for {}", request.method);
        let code = ErrorCode::InvalidParams as i32;
        session.send(Message::Response(Response::new_err(id, code, error)))?;
        return Ok(None);
    };
    let diagnostics = matches!(query, Query::Diagnostics(_));
    let job = session
        .running
        .start(id.clone(), query.uri().clone(), diagnostics);
    let session = Arc::clone(session);
    let documents = Arc::clone(documents);
    Ok(Some(std::thread::spawn(move || {
        let answer = || session.answer(&query, &documents, &job.cancel);
        // Every request needs a response, even when its check panics.
        let response = std::panic::catch_unwind(std::panic::AssertUnwindSafe(answer))
            .unwrap_or_else(|_| Err("the check panicked".into()));
        let response = match response {
            Ok(result) => Response {
                id: id.clone(),
                response_result: Ok(result),
            },
            Err(error) => Response::new_err(id.clone(), ErrorCode::InternalError as i32, error),
        };
        session.running.finish(&id);
        if let Err(error) = session.send(Message::Response(job.conclude(response))) {
            eprintln!("{SERVER_NAME}: {error}");
        }
    })))
}

/// What a request asks about a document.
enum Query {
    Diagnostics(Uri),
    Actions(Uri, Range),
}

impl Query {
    const fn uri(&self) -> &Uri {
        match self {
            Self::Diagnostics(uri) | Self::Actions(uri, _) => uri,
        }
    }
}

impl Session {
    fn send(&self, message: Message) -> Result<(), String> {
        self.connection
            .sender
            .send(message)
            .map_err(|error| error.to_string())
    }

    fn warn(&self, message: String) -> Result<(), String> {
        self.send(Message::Notification(Notification::new(
            ShowMessage::METHOD.to_owned(),
            ShowMessageParams {
                typ: MessageType::WARNING,
                message,
            },
        )))
    }

    /// Whether checks of other documents can read this one, so that a change to
    /// it can change their diagnostics.
    fn others_read(&self, uri: &Uri) -> bool {
        use omnicaliber_core::execution::linked_source::{has_source_facts, is_plain_text_peer};
        if !uri.as_str().starts_with("file://") {
            return false;
        }
        let path = uri_to_path(uri, &self.workspace_root);
        // A rule on another document can name this file even when overrides
        // disable the rule here. Refresh on eligible paths without running plugins.
        is_plain_text_peer(&path)
            || has_source_facts(&path.to_string_lossy())
            || self.trusted.workspace_trusted()
                && crate::server_context::names_source(&self.workspace_root, &path)
    }

    /// Answer from the documents as they were when the request arrived. One
    /// that isn't open yields an empty result rather than an error.
    fn answer(
        &self,
        query: &Query,
        documents: &HashMap<Uri, String>,
        cancel: &Cancellation,
    ) -> Result<serde_json::Value, String> {
        let uri = query.uri();
        let text = documents.get(uri);
        let report = match text {
            Some(text) => tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| format!("cannot start lint runtime: {error}"))?
                .block_on(self.lint(uri, text, documents, cancel)),
            None => Ok(BufferReport::default()),
        };
        let text = text.map_or("", String::as_str);
        match query {
            Query::Diagnostics(_) => {
                let report = DocumentDiagnosticReport::Full(RelatedFullDocumentDiagnosticReport {
                    related_documents: None,
                    full_document_diagnostic_report: FullDocumentDiagnosticReport {
                        result_id: None,
                        items: self.diagnostics(text, &report),
                    },
                });
                serde_json::to_value(DocumentDiagnosticReportResult::Report(report))
            }
            Query::Actions(_, range) => serde_json::to_value(
                report
                    .map(|report| self.actions(uri, text, *range, &report))
                    .unwrap_or_default(),
            ),
        }
        .map_err(|error| error.to_string())
    }

    /// Lint a buffer, log its failures, and warn about rules that can't run.
    async fn lint(
        &self,
        uri: &Uri,
        text: &str,
        documents: &HashMap<Uri, String>,
        cancel: &Cancellation,
    ) -> Result<BufferReport, String> {
        let _permit = tokio::select! {
            permit = self.checks.acquire() => permit.map_err(|error| error.to_string())?,
            () = cancel.wait() => return Err("cancelled".into()),
        };
        let path = uri_to_path(uri, &self.workspace_root);
        let report = crate::server_context::run_buffer_lint(BufferRequest {
            workspace_root: &self.workspace_root,
            path: &path,
            format: unnamed_format(uri, &path),
            text,
            buffers: buffers(documents, &self.workspace_root),
            trusted: &self.trusted,
            cancel: cancel.clone(),
        })
        .await;
        if cancel.cancelled() {
            return report;
        }
        match &report {
            Ok(report) => {
                for error in &report.errors {
                    eprintln!("{SERVER_NAME}: {}: {}", path.display(), error.message);
                }
                let update = |announced: &Mutex<Announced>, rules: &BTreeSet<String>| {
                    announced
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .update(uri, rules.clone())
                };
                if let Some(rules) = update(&self.blocked, &report.blocked) {
                    self.warn(format!(
                        "{SERVER_NAME} didn't run {rules}, because the configuration names \
                         programs for these rules. To run them, start the server with \
                         --allow-config-commands and the absolute path of a folder that holds \
                         the workspace and its configuration."
                    ))?;
                }
                if let Some(rules) = update(&self.unserved, &report.unserved) {
                    self.warn(format!(
                        "{SERVER_NAME} didn't run {rules}, because the language server doesn't \
                         supply what they need. To run them, check the file with the \
                         `omnicaliber` command."
                    ))?;
                }
            }
            Err(error) => eprintln!("{SERVER_NAME}: {}: {error}", path.display()),
        }
        report
    }

    /// Map findings and failures to diagnostics. A failure without a location goes
    /// at the document start, so a malformed buffer is visible rather than
    /// silently clean.
    fn diagnostics(&self, text: &str, report: &Result<BufferReport, String>) -> Vec<Diagnostic> {
        let report = match report {
            Ok(report) => report,
            Err(error) => return vec![whole_document_error(error)],
        };
        let index = LineIndex::new(text, self.encoding);
        let errors = report.errors.iter().map(|error| {
            let mut diagnostic = whole_document_error(&error.message);
            if let Some(span) = &error.span {
                diagnostic.range = index.range(span);
            }
            diagnostic
        });
        let findings = report
            .findings
            .iter()
            .map(|finding| diagnostic(&index, finding));
        errors.chain(findings).collect()
    }

    /// Quick fixes for findings that touch `range` and carry an applicable fix.
    fn actions(
        &self,
        uri: &Uri,
        text: &str,
        range: Range,
        report: &BufferReport,
    ) -> CodeActionResponse {
        let index = LineIndex::new(text, self.encoding);
        let selection_start = index.offset(range.start);
        let selection_end = index.offset(range.end);
        let mut actions = CodeActionResponse::new();
        for finding in &report.findings {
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
                uri, &index, finding, fix,
            )));
        }
        actions
    }
}

/// Build one quick-fix code action from a finding's fix, carrying the diagnostic
/// it resolves. A safe fix is preferred; an unsafe fix is offered but not auto
/// applied and is labeled as such.
fn code_action(
    uri: &Uri,
    index: &LineIndex,
    finding: &crate::server_context::LspFinding,
    fix: &crate::server_context::LspFix,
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
fn diagnostic(index: &LineIndex, finding: &crate::server_context::LspFinding) -> Diagnostic {
    let message = match finding.confidence {
        Some(confidence) => format!("{} (confidence {confidence:.2})", finding.message),
        None => finding.message.clone(),
    };
    Diagnostic {
        range: index.range(&finding.span),
        severity: Some(severity(finding.severity)),
        code: Some(NumberOrString::String(finding.rule_id.clone())),
        code_description: finding
            .documentation_url
            .as_ref()
            .and_then(|url| url.parse().ok())
            .map(|href| CodeDescription { href }),
        source: Some(SERVER_NAME.to_owned()),
        message,
        related_information: finding.peer.as_ref().and_then(|(path, fragment)| {
            let uri = reqwest::Url::from_file_path(path)
                .ok()?
                .as_str()
                .parse()
                .ok()?;
            let mut range =
                LineIndex::new(&fragment.context, index.encoding).range(&fragment.context_span);
            let offset = as_u32(fragment.line.saturating_sub(1));
            range.start.line += offset;
            range.end.line += offset;
            Some(vec![lsp_types::DiagnosticRelatedInformation {
                location: lsp_types::Location { uri, range },
                message: finding.message.clone(),
            }])
        }),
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

/// Apply a document-lifecycle notification to the in-memory buffer cache, and
/// return the document whose text changed. A malformed notification is ignored
/// rather than crashing the session.
fn apply_notification(
    notification: &Notification,
    documents: &mut HashMap<Uri, String>,
) -> Option<Uri> {
    match notification.method.as_str() {
        DidOpenTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidOpenTextDocumentParams>(notification.params.clone())
            {
                documents.insert(params.text_document.uri.clone(), params.text_document.text);
                return Some(params.text_document.uri);
            }
        }
        DidChangeTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidChangeTextDocumentParams>(notification.params.clone())
            {
                // Full-document sync: the last content change carries the whole
                // buffer, so it replaces the cached text.
                if let Some(change) = params.content_changes.into_iter().next_back() {
                    documents.insert(params.text_document.uri.clone(), change.text);
                    return Some(params.text_document.uri);
                }
            }
        }
        DidCloseTextDocument::METHOD => {
            if let Ok(params) =
                serde_json::from_value::<DidCloseTextDocumentParams>(notification.params.clone())
            {
                return documents
                    .remove(&params.text_document.uri)
                    .map(|_| params.text_document.uri);
            }
        }
        _ => {}
    }
    None
}

/// Open buffers by path, so linked files resolve to unsaved editor text.
fn buffers(documents: &HashMap<Uri, String>, workspace_root: &Path) -> Vec<(PathBuf, String)> {
    // An unsaved `untitled:` buffer has no path, so it never shadows a file.
    documents
        .iter()
        .filter(|(uri, _)| uri.as_str().starts_with("file://"))
        .map(|(uri, text)| (uri_to_path(uri, workspace_root), text.clone()))
        .collect()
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

/// A buffer that was never saved, such as `untitled:Untitled-1`, may have no
/// extension to go by. It reads as Markdown, like stdin.
fn unnamed_format(uri: &Uri, path: &Path) -> Option<&'static str> {
    (uri.as_str().starts_with("untitled:") && path.extension().is_none()).then_some("markdown")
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
    use super::{Encoding, LineIndex, percent_decode, unnamed_format, uri_to_path};
    use lsp_types::{Position, Uri};
    use std::path::Path;
    use std::str::FromStr;

    fn untrusted(root: &Path) -> crate::server_context::TrustedFolders {
        crate::server_context::TrustedFolders::new(&[], root).unwrap()
    }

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
    fn only_unsaved_buffers_without_an_extension_default_to_markdown() {
        for (uri, expected) in [
            ("untitled:Untitled-1", Some("markdown")),
            ("untitled:paper.tex", None),
            ("file:///ws/README", None),
            ("vscode-vfs://github/a/b/README", None),
        ] {
            let uri = Uri::from_str(uri).unwrap();
            let path = uri_to_path(&uri, Path::new("/ws"));
            assert_eq!(unnamed_format(&uri, &path), expected, "{}", uri.as_str());
        }
    }

    #[test]
    fn percent_decode_passes_plain_text_through() {
        assert_eq!(percent_decode("plain.md"), "plain.md");
        assert_eq!(percent_decode("a%2Fb"), "a/b");
    }

    // Drive the real event loop over an in-memory connection: initialize, open a
    // buffer with an em dash that the project flags, pull
    // diagnostics, and shut down. Proves the whole path from transport through
    // the buffer lint and encoding, not just the helpers above.
    #[test]
    fn serves_pull_diagnostics_end_to_end() {
        use lsp_server::{
            Connection, Message, Notification as WireNotification, Request as WireRequest,
            RequestId,
        };
        use serde_json::json;

        let (server, client) = Connection::memory();
        // Not the shared temporary directory: a stray `omnicaliber.json` there
        // would change which rules run.
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("omnicaliber.json"),
            r#"{"rules":{"omnicaliber/no-em-dash":{}}}"#,
        )
        .unwrap();
        let uri = format!("file://{}", root.join("lsp_probe.md").display());

        let server_root = root.to_path_buf();
        let handle = std::thread::spawn(move || {
            super::serve_connection(server, server_root.clone(), untrusted(&server_root)).unwrap();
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
                    && item["codeDescription"]["href"]
                        == json!(
                            "https://www.omnicaliber.com/reference/rules/#omnicaliberno-em-dash"
                        )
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

    #[test]
    fn editing_a_linked_buffer_refreshes_the_linking_file() {
        check_linked_refresh(
            "limits.ts",
            r#"{"rules":{"omnicaliber/sync":{}}}"#,
            "// omnicaliber-sync: limits.ts\npub const MAX: u64 = 10_000_000;\n",
            "export const MAX = 20_000_000;\n",
            "export const MAX = 1e7;\n",
            "omnicaliber/sync",
        );
    }

    #[test]
    fn an_exact_text_peer_refreshes_without_workspace_trust() {
        check_linked_refresh(
            "INVENTORY",
            r#"{"rules":{"omnicaliber/name-sets":{"options":{"comparisons":[{
                "left":{"file":"limits.rs","select":{"pattern":"(MAX)"}},
                "right":{"file":"INVENTORY","select":{"pattern":"(MAX)"}},
                "relation":"equal"
            }]}}}}"#,
            "pub const MAX: u64 = 1;",
            "",
            "MAX",
            "omnicaliber/name-sets",
        );
    }

    fn check_linked_refresh(
        peer: &str,
        config: &str,
        source: &str,
        stale: &str,
        current: &str,
        rule: &str,
    ) {
        use lsp_server::{
            Connection, Message, Notification as WireNotification, Request as WireRequest,
            RequestId,
        };
        use serde_json::json;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join("omnicaliber.json"), config).unwrap();
        std::fs::write(root.join(peer), stale).unwrap();
        let root = root.canonicalize().unwrap();
        let source_uri = format!("file://{}", root.join("limits.rs").display());
        let target_uri = format!("file://{}", root.join(peer).display());
        let (server, client) = Connection::memory();
        let server_root = root.clone();
        let handle = std::thread::spawn(move || {
            super::serve_connection(server, server_root.clone(), untrusted(&server_root)).unwrap();
        });
        let send = |message: Message| client.sender.send(message).unwrap();
        let notify = |method: &str, params: serde_json::Value| {
            send(Message::Notification(WireNotification::new(
                method.to_owned(),
                params,
            )));
        };
        let expect_refresh = || {
            let Message::Request(request) = client
                .receiver
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
            else {
                panic!("expected a diagnostic refresh");
            };
            assert_eq!(request.method, "workspace/diagnostic/refresh");
        };
        let codes = |id: i32| {
            send(Message::Request(WireRequest::new(
                RequestId::from(id),
                "textDocument/diagnostic".to_owned(),
                json!({ "textDocument": { "uri": source_uri } }),
            )));
            loop {
                if let Message::Response(response) = client.receiver.recv().unwrap() {
                    let result = response.response_result.unwrap();
                    return result["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|item| item["code"].as_str().unwrap_or_default().to_owned())
                        .collect::<Vec<_>>();
                }
            }
        };
        send(Message::Request(WireRequest::new(
            RequestId::from(1),
            "initialize".to_owned(),
            json!({ "capabilities": { "workspace": { "diagnostics": { "refreshSupport": true } } } }),
        )));
        let Message::Response(response) = client.receiver.recv().unwrap() else {
            panic!("expected the initialize response");
        };
        assert_eq!(
            response.response_result.unwrap()["capabilities"]["diagnosticProvider"]["interFileDependencies"],
            json!(true)
        );
        notify("initialized", json!({}));
        notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": source_uri, "languageId": "rust", "version": 1,
                "text": source } }),
        );
        expect_refresh();
        notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": target_uri, "languageId": "plaintext", "version": 1,
                "text": stale } }),
        );
        expect_refresh();
        assert_eq!(codes(2), [rule]);
        notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": target_uri, "version": 2 },
                "contentChanges": [{ "text": current }] }),
        );
        expect_refresh();
        assert_eq!(codes(3), [""; 0]);
        notify(
            "textDocument/didClose",
            json!({"textDocument":{"uri":target_uri}}),
        );
        expect_refresh();
        assert_eq!(codes(4), [rule]);
        send(Message::Request(WireRequest::new(
            RequestId::from(5),
            "shutdown".to_owned(),
            json!(null),
        )));
        notify("exit", json!(null));
        handle.join().unwrap();
    }

    // A bare `exit` (no preceding `shutdown`) must end the loop on its own, not
    // hang until the pipe closes. The thread join completing proves it returned.
    #[test]
    fn bare_exit_notification_ends_the_loop() {
        use lsp_server::{
            Connection, Message, Notification as WireNotification, Request as WireRequest,
            RequestId,
        };
        use serde_json::json;

        let (server, client) = Connection::memory();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let handle = std::thread::spawn(move || {
            super::serve_connection(server, root.clone(), untrusted(&root)).unwrap();
        });
        client
            .sender
            .send(Message::Request(WireRequest::new(
                RequestId::from(1),
                "initialize".to_owned(),
                json!({ "capabilities": {} }),
            )))
            .unwrap();
        assert!(matches!(
            client.receiver.recv().unwrap(),
            Message::Response(_)
        ));
        client
            .sender
            .send(Message::Notification(WireNotification::new(
                "initialized".to_owned(),
                json!({}),
            )))
            .unwrap();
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
