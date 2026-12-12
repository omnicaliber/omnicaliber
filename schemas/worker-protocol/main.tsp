import "@typespec/json-schema";

using TypeSpec.JsonSchema;

/**
 * Worker wire protocol, version 1 (ADR 0008). Language-agnostic workers speak
 * this JSON over stdin/stdout. The host builds requests and deserializes the
 * result payloads; a worker may still emit raw JSON, but these types are the
 * authoritative contract. Field names match the bytes on the wire exactly.
 */
@jsonSchema
namespace WorkerProtocol;

/** Half-open UTF-8 byte range `[start, end)` within the analyzed text. */
model Span {
  /** Inclusive start, as a UTF-8 byte offset. */
  @minValue(0)
  start: integer;

  /** Exclusive end, as a UTF-8 byte offset. */
  @minValue(0)
  end: integer;
}

/** Content identity of exact original bytes, independent of path. */
model Snapshot {
  /** Lowercase hex SHA-256 of the captured bytes. */
  digest: string;

  /** Length of the captured bytes. */
  @minValue(0)
  byte_length: integer;
}

/** Decoded prose handed to a rule, with its precomputed word count. */
model Prose {
  text: string;

  /** Word count of the decoded prose. */
  @minValue(0)
  words: integer;
}

// ---- Requests: host -> worker -------------------------------------------

/** Common request envelope; `operation` discriminates the concrete request. */
@discriminator("operation")
model Request {
  /** Protocol version; always 1 for this schema. */
  protocol: 1;

  /** Exported adapter, rule, or reporter name within the worker. */
  export: string;

  /** Caller-supplied options, validated against the export's own schema. */
  options: Record<unknown>;
}

/** Decode a source document into mapped prose fragments. */
model AdaptRequest extends Request {
  operation: "adapt";
  source: string;

  /** Opaque snapshot the adapter must echo back unchanged. */
  snapshot: Snapshot;
}

/** Run a rule over decoded prose and return findings. */
model CheckRequest extends Request {
  operation: "check";
  prose: Prose;
  snapshot: Snapshot;
}

/** Render a completed run report. The report payload is opaque in protocol 1. */
model ReportRequest extends Request {
  operation: "report";
  report: Record<unknown>;
}

// ---- Result payloads: worker -> host ------------------------------------

/**
 * Fix safety tier (ADR 0019). `safe` is applied by default, `unsafe` only under
 * an explicit opt-in flag, and `display` is shown to the author but never applied
 * automatically. Orthogonal to a finding's severity and confidence.
 */
enum FixSafety {
  safe: "safe",
  unsafe: "unsafe",
  display: "display",
}

/**
 * One machine-applicable edit: replace the source bytes in `span` with
 * `replacement`. Offsets are source bytes on the analyzed snapshot, never decoded
 * or normalized prose indices. An empty `replacement` is a deletion; a zero-width
 * span is an insertion.
 */
model Edit {
  span: Span;
  replacement: string;
}

/**
 * A proposed remedy for a finding (ADR 0019): a safety tier and the ordered edits
 * that realize it. Edits within one fix must not overlap. Optional: a rule that
 * only diagnoses omits it.
 */
model Fix {
  safety: FixSafety;
  edits: Edit[];
}

/** One rule finding over a span of the analyzed representation. */
model Finding {
  span: Span;
  message: string;

  /** Optional machine-applicable remedy; absent when the rule only diagnoses. */
  fix?: Fix;
}

/** `check` result: every finding the rule produced. */
model Checked {
  findings: Finding[];
}

/** A decoded prose fragment mapped back to original source bytes. */
model MappedText {
  text: string;
  span: Span;
}

/**
 * `adapt` result. `snapshot` is the opaque value from the request, echoed
 * unchanged so the host can confirm identity; its shape is not reinterpreted.
 */
model Adapted {
  snapshot: unknown;

  /** Fragments in document order; `null` marks a block separator. */
  fragments: (MappedText | null)[];
}

/** `report` result: the rendered report text. */
model ReportResult {
  text: string;
}

// ---- Response envelope: worker -> host ----------------------------------

/**
 * Common response envelope. `id` and `version` must match the worker manifest.
 * A response carries either a `result` or an `error`.
 */
model Response {
  protocol: 1;
  id: string;
  version: string;
}

model CheckResponse extends Response {
  result: Checked;
}

model AdaptResponse extends Response {
  result: Adapted;
}

model ReportResponse extends Response {
  result: ReportResult;
}

/** Failure response; `error` is a human-readable message. */
model ErrorResponse extends Response {
  error: string;
}

/** One ordered heading with an opaque identity and original UTF-8 envelope. */
model HeadingFact {
  id: string;
  scope: string;
  @minValue(1)
  @maxValue(4294967295)
  level: integer;
  span: Span;
}

/** Complete heading extraction under the native adapter eligibility contract. */
model SourceIdentity { role: string; path: string; }
model AvailableSource { path: string; capabilities: string[]; }

model HeadingFacts {
  source: SourceIdentity;
  /** SHA-256 of the canonical host payload before adding this identity. */
  identity: string;
  capability: "omnicaliber/headings@1";
  snapshot: Snapshot;
  complete: true;
  headings: HeadingFact[];
}


/** Named scalar projection. Decimal values preserve original JSON spelling. */
model StringValue { kind: "string"; value: string; }
model DecimalValue { kind: "decimal"; value: string; }
model BooleanValue { kind: "boolean"; value: boolean; }
model NullValue { kind: "null"; }
model MissingValue { kind: "missing"; }

/** Original field address within the single root record. */
model FieldLocation {
  pointer: string;
  span: Span;
  coarse: boolean;
}

/** A requested scalar; absence has no invented source location. */
model ScalarField {
  id: string;
  selector: string;
  value: StringValue | DecimalValue | BooleanValue | NullValue | MissingValue;
  location?: FieldLocation;
}

/** Complete named scalar selection from a single JSON or YAML root record. */
model StructuredFields {
  source: SourceIdentity;
  /** Includes selectors and aliases, so different projections have different identities. */
  identity: string;
  capability: "omnicaliber/structured-fields@1";
  snapshot: Snapshot;
  complete: true;
  fields: ScalarField[];
}

/** One selected record; aliases refer to scalar IDs in the projection. */
model ProjectedRecord {
  id: string;
  pointer: string;
  fields: Record<string>;
  errors: string[];
}
/** Bounded enumeration, retaining malformed records and original field evidence. */
model StructuredRecords {
  source: SourceIdentity;
  identity: string;
  capability: "omnicaliber/structured-records@1";
  snapshot: Snapshot;
  complete: true;
  selector: string;
  @maxItems(256)
  records: ProjectedRecord[];
  fields: ScalarField[];
  errors: string[];
}

/** Manifest opt-in: `omnicaliber/fact-inputs@1`. Input names are rule-local. */
model InputCheckRequest extends Request {
  operation: "check-inputs@1";
  plan?: string;
  inputs: Record<HeadingFacts | StructuredFields | StructuredRecords | CodeComments | Declarations | RelationshipFacts | DependencyFacts | CodeDiagnostics | MappedProse>;
}

/** Echo every supplied projection, including for zero findings. */
model InputIdentity {
  identity: string;
  capability: "omnicaliber/code-diagnostics@1" | "omnicaliber/code-dependencies@1" | "omnicaliber/structured-records@1" | "omnicaliber/mapped-prose@1" | "omnicaliber/relationships@1" | "omnicaliber/headings@1" | "omnicaliber/structured-fields@1" | "omnicaliber/code-comments@1" | "omnicaliber/declarations@1";
  snapshot: Snapshot;
}
model InputReference {
  span?: Span;
  input: string;
  identity: string;
  fact: string;
}
model InputFinding {
  @minItems(1)
  facts: InputReference[];
  message: string;
}
model TargetOutcome {
  input: string;
  identity: string;
  target: string;
  status: "failed" | "inconclusive";
  reason: string;
}
model ProseSegment { id: string; text: string; span: Span; confidence?: float64; }
model MappedProse {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: "omnicaliber/mapped-prose@1";
  representation: Snapshot;
  extraction: Record<unknown>;
  format: string;
  provider: string;
  complete: boolean;
  segments: ProseSegment[];
  outcomes: ExtractionOutcome[];
}
model RelationshipDeclaration {
  kind: string;
  owner: string;
  revision: string;
  source_role: string;
  target_role: string;
  attributes_schema: Record<unknown>;
  assertion_shape: string;
  coverage_contract: string;
}
model RelationshipNode {
  id: string;
  role: string;
  attributes: Record<unknown>;
  evidence: string;
  absence_complete: boolean;
}
model RelationshipEdge {
  source: string;
  target: string;
  kind: string;
  evidence: string;
}
model ExtractionOutcome {
  target: string;
  status: "failed" | "inconclusive";
  reason: string;
}
model RelationshipFacts {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: "omnicaliber/relationships@1";
  selection: GraphRequest;
  scope: string;
  complete: boolean;
  declarations: Record<RelationshipDeclaration>;
  nodes: RelationshipNode[];
  edges: RelationshipEdge[];
  outcomes: ExtractionOutcome[];
}
model InputsChecked {
  outcomes?: TargetOutcome[];
  /** Evaluation failures make the rule incomplete without discarding valid findings. */
  errors?: string[];
  plan?: string;
  inputs: Record<InputIdentity>;
  findings: InputFinding[];
}
model InputCheckResponse extends Response { result: InputsChecked; }

/** One optional round, negotiated by `omnicaliber/plan-inputs@1`. */
model FactCapability {
  capability: string;
  supported: boolean;
  selection: string;
}
model PlanLimits {
  inputs: integer;
  fields: integer;
  selector_bytes: integer;
  name_bytes: integer;
}
model InputPlanRequest extends Request {
  operation: "plan-inputs@1";
  request_identity: string;
  snapshot: Snapshot;
  capabilities: FactCapability[];
  limits: PlanLimits;
  sources: Record<AvailableSource>;
}
model GraphRequest { scope: string; kinds: string[]; }
model PlannedInput {
  records?: string;
  graph?: GraphRequest;
  source?: string;
  name: string;
  capability: string;
  fields: Record<string>;
}
model InputsPlanned {
  request_identity: string;
  @minItems(1)
  @maxItems(32)
  requests: PlannedInput[];
}
model InputPlanResponse extends Response { result: InputsPlanned; }

/** Worker-to-host callback during a `decisions@1` check; one JSON line per message. */
model DecisionCall {
  operation: "decide@1";
  /** Unique within this check. Billing identity comes from the host. */
  id: string;
  /** Text evidence, never provider credentials. */
  state: string;
  /** Named yes/no instructions answered with probabilities in [0, 1]. */
  questions: Record<string>;
}
model DecisionResult {
  `model`: string;
  answers: Record<float64>;
}
model DecisionReply {
  id: string;
  result?: DecisionResult;
  error?: string;
}

/** Comment extraction uses original UTF-8 spans; the host supplies all source text. */
model ExtractCommentsRequest extends Request {
  operation: "extract-comments@1";
  source: string;
  snapshot: Snapshot;
}
model CodeComment {
  span: Span;
  fragments: MappedText[];
  context: Span | null;
  context_complete: boolean;
  documentation: boolean;
}
model ExtractedComments {
  snapshot: Snapshot;
  comments: CodeComment[];
  errors: string[];
}
model ExtractCommentsResponse extends Response { result: ExtractedComments; }
/** Host-validated comment and syntax evidence for semantic rules. */
model CommentFact {
  id: string;
  text: string;
  context_id?: string;
  context: string;
  context_complete: boolean;
  documentation: boolean;
}
model CodeComments {
  source: SourceIdentity;
  identity: string;
  capability: "omnicaliber/code-comments@1";
  snapshot: Snapshot;
  complete: boolean;
  errors: string[];
  comments: CommentFact[];
}

/**
 * A declared value compared by meaning. Numbers are exact decimals in canonical
 * form: an optional `-`, no leading zeros, no exponent, and no trailing
 * fractional zeros, so `10_000_000`, `1e7`, and `10000000.0` are all `10000000`.
 */
model NumberValue { kind: "number"; value: string; }
/** A value that is not a literal, such as an expression, reference, or collection. */
model NotEvaluableValue { kind: "not-evaluable"; reason: string; }
union DeclarationValue { StringValue, NumberValue, BooleanValue, NullValue, NotEvaluableValue }
/** Declaration forms: Rust/JS `const`, Rust `static`, other bindings, and configuration keys. */
enum DeclarationKind { constant: "constant", static: "static", variable: "variable", key: "key" }

/** Declaration extraction uses original UTF-8 spans; the host supplies all source text. */
model ExtractDeclarationsRequest extends Request {
  operation: "extract-declarations@1";
  source: string;
  snapshot: Snapshot;
}
model SourceDeclaration {
  /** Declared name; configuration keys use dotted key paths. */
  name: string;
  kind: DeclarationKind;
  /** The whole declaration statement. */
  span: Span;
  name_span: Span;
  value_span: Span | null;
  value: DeclarationValue;
  /** Literal body text of the comments directly above the declaration. */
  leading_comments: MappedText[];
}
model ExtractedDeclarations {
  snapshot: Snapshot;
  declarations: SourceDeclaration[];
  errors: string[];
}
model ExtractDeclarationsResponse extends Response { result: ExtractedDeclarations; }
/** Host-validated declaration evidence for rules. */
model DeclarationFact {
  /** Evidence for the whole declaration. */
  id: string;
  name: string;
  kind: DeclarationKind;
  value: DeclarationValue;
  /** Evidence for the value expression, when one exists. */
  value_id?: string;
  /** Leading comment text joined with newlines, with evidence, when present. */
  comment?: string;
  comment_id?: string;
}
model Declarations {
  source: SourceIdentity;
  identity: string;
  capability: "omnicaliber/declarations@1";
  snapshot: Snapshot;
  complete: boolean;
  errors: string[];
  declarations: DeclarationFact[];
}

/** Dependency extraction operates only on immutable captured files. */
model DependencySource { source: string; snapshot: Snapshot; }
model ExtractDependenciesRequest extends Request {
  operation: "extract-dependencies@1";
  request_identity: string;
  files: Record<DependencySource>;
  terminals: string[];
}
model DependencyNode {
  id: string;
  file?: string;
  kind: "module" | "stdlib" | "terminal" | "unresolved";
}
model DependencyImport {
  source: string;
  target: string;
  file: string;
  span: Span;
  kind: "runtime" | "type-only";
}
model ExtractedDependencies {
  request_identity: string;
  producer: string;
  scanned: string[];
  nodes: DependencyNode[];
  imports: DependencyImport[];
  outcomes: ExtractionOutcome[];
}
model ExtractDependenciesResponse extends Response { result: ExtractedDependencies; }
model DependencyFacts {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: "omnicaliber/code-dependencies@1";
  complete: boolean;
  coverage: string;
  extraction: Record<unknown>;
  nodes: DependencyNode[];
  edges: RelationshipEdge[];
  outcomes: ExtractionOutcome[];
}

/** Compiler/scanner results retain their own scope instead of asserting a graph. */
model ExtractCodeDiagnosticsRequest extends Request {
  operation: "extract-code-diagnostics@1";
  request_identity: string;
  files: Record<DependencySource>;
  terminals: string[];
}
model CodeDiagnostic { file: string; span: Span; message: string; }
model DiagnosticFact { id: string; message: string; }
model ExtractedCodeDiagnostics {
  request_identity: string;
  producer: string;
  coverage: string;
  scanned: string[];
  diagnostics: CodeDiagnostic[];
  outcomes: ExtractionOutcome[];
}
model ExtractCodeDiagnosticsResponse extends Response { result: ExtractedCodeDiagnostics; }
model CodeDiagnostics {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: "omnicaliber/code-diagnostics@1";
  complete: boolean;
  coverage: string;
  extraction: Record<unknown>;
  diagnostics: DiagnosticFact[];
  outcomes: ExtractionOutcome[];
}
