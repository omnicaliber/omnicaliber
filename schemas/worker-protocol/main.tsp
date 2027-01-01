import "@typespec/json-schema";

using TypeSpec.JsonSchema;

/**
 * Worker wire protocol, version 2 (ADR 0062). Language-agnostic workers speak
 * this over stdin/stdout, as lines of JSON or as MessagePack (ADR 0063). A worker
 * answers requests until its input ends, and sends only responses to stdout. The
 * host builds requests and deserializes the result payloads; a worker may still
 * emit raw values, but these types are the authoritative contract. Field names match the
 * bytes on the wire exactly.
 */
@jsonSchema
namespace WorkerProtocol;

/** Half-open UTF-8 byte range `[start, end)` within the text that its owner names. */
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

/**
 * Where a field is in the source. Both spans are nonempty, so a
 * finding can report either one.
 */
model DataLocation {
  /** A JSON Pointer into the decoded input, such as `/tags/0`. */
  pointer: string;

  /** The field's name. Absent for the root and list items. */
  key?: Span;

  /** The value as written, with its quotes. Absent for a list, a mapping, and an empty value. */
  value?: Span;
}

/** A document's decoded YAML front matter. */
model FrontMatter {
  /**
   * The decoded fields. Empty front matter has no fields, and a document without
   * front matter has `null`. The order of a JSON object's keys has no meaning, so
   * use `locations` for the order in the source.
   */
  fields: Record<unknown> | null;

  /** Every field and list item in source order, each before the ones inside it. */
  locations: DataLocation[];
}

/** One decoded YAML or JSON file. */
model ParsedData {
  value: unknown;
  /** Root first, then fields and list items in source order. */
  locations: DataLocation[];
}

// ---- Requests: host -> worker -------------------------------------------

/** Common request envelope; `operation` discriminates the concrete request. */
@discriminator("operation")
model Request {
  /** Protocol version; always 2 for this schema. */
  protocol: 2;

  /** Numbers this process's requests from 1. Every response repeats it. */
  @minValue(1)
  request: integer;
}

/** A request for one export, which takes one response. */
model ExportRequest extends Request {
  /** Exported adapter, fetcher, rule, or reporter name within the worker. */
  export: string;

  /** Caller-supplied options, validated against the export's own schema. */
  options: Record<unknown>;
}

/** Read one resource using a repository-defined fetcher. */
model FetchRequest extends ExportRequest {
  operation: "fetch";
  url: string;
}

/** List one bounded collection through an explicitly selected fetcher. */
model EnumerateRequest extends ExportRequest {
  operation: "enumerate";
  url: string;
}

/** Omit evidence to request a subsequent fetch by the same export. */
model ListedResource {
  id: string;
  url: string;
  revision: string;
  evidence?: Fetched;
}

/** Discovery coverage is independent of the completeness of each capture. */
model Enumerated {
  scope: string;
  items: ListedResource[];
  errors: string[];
}

/** Text representation. The host derives the filename from the name and format. */
model FetchedArtifact {
  name: string;
  format: "md" | "txt" | "json" | "html";
  content: string;
}

/** A worker reports missing coverage alongside the inputs it obtained. */
model Fetched {
  id: string;
  scope: string;
  artifacts: FetchedArtifact[];
  errors: string[];
}

/** Decode a source document into mapped prose fragments. */
model AdaptRequest extends ExportRequest {
  operation: "adapt";
  source: string;

  /** Opaque snapshot the adapter must echo back unchanged. */
  snapshot: Snapshot;
}

/** One rule to run on a document. */
model RuleCheck {
  /** Exported rule name within the worker. */
  export: string;

  /** Caller-supplied options, validated against the rule's own schema. */
  options: Record<unknown>;
}

/** Local storage callback. Only the host chooses the storage partition. */
model CacheCall {
  operation: "cache@1";
  id: string;
  action: "get" | "put" | "invalidate";
  source: string;
  revision: string;
  ttl_seconds: uint32;
  value?: string;
}

model CacheResult {
  status: string;
  @minValue(0)
  age_seconds?: integer;
  value?: string;
}

model CacheReply {
  id: string;
  result: CacheResult;
}

/** Complete preorder for `markdown_tree@1`. Indexes belong to the request snapshot. */
model MarkdownNode {
  kind: "document" | "table" | "table_head" | "table_row" | "table_cell"
      | "paragraph" | "heading" | "block_quote" | "list" | "item"
      | "fenced_code" | "indented_code" | "html_block" | "footnote_definition"
      | "emphasis" | "strong" | "link" | "image" | "text" | "inline_code"
      | "html" | "inline_html" | "footnote_reference" | "soft_break"
      | "hard_break" | "thematic_break";
  span: Span;
  @minValue(0)
  parent?: integer;
  @minValue(1)
  @maxValue(6)
  level?: integer;
  /** Decoded target on every link and image, including empty destinations. */
  destination?: string;
  /** Full source range of the effective reference definition. */
  definition_span?: Span;
  link_kind?: "inline" | "reference" | "collapsed" | "shortcut" | "autolink" | "email";
}

/**
 * Run rules on one document. The worker writes one response for each entry of
 * `checks`, in order, as soon as that rule finishes. The host can then keep the
 * finished rules' findings when a later rule crashes or runs out of time.
 */
model CheckRequest extends Request {
  /** Last callback reply when resuming a sandboxed check. */
  cache_reply?: CacheReply;
  /** The host offers local storage for this check. */
  cache_enabled?: boolean;
  operation: "check";

  /** Absolute path of the configuration's directory. */
  root: string;

  /**
   * The checked file's path, relative to `root` and separated by `/`. It's
   * absolute when the file is outside `root`, so joining it to `root` always
   * names the file. Symbolic links aren't resolved. Absent for standard input.
   */
  path?: string;

  /** Present with source when the manifest requests `markdown_tree@1`. */
  markdown_tree?: MarkdownNode[];

  snapshot: Snapshot;

  /** Present when the rules require `prose`. */
  prose?: Prose;

  /** The file's exact text, present when the rules require `source`. */
  source?: string;

  /** Whole comments in source order, requested alongside source. */
  comment_spans?: DocumentComments;

  /** Present when the rules require `front_matter`. */
  front_matter?: FrontMatter;
  data?: ParsedData;

  /** Rules that require the same inputs. */
  @minItems(1)
  checks: RuleCheck[];
}

/**
 * Collect facts from one file of a file-set rule (ADR 0064). The host sends one
 * request for each file and set, in no particular order.
 */
model CollectRequest extends ExportRequest {
  operation: "collect";

  /** The manifest's name for the set that the file is in. */
  set: string;

  /** Absolute path of the configuration's directory. */
  root: string;

  /** The file's path, relative to `root` and separated by `/`. */
  path: string;

  /** Present with source when the manifest requests `markdown_tree@1`. */
  markdown_tree?: MarkdownNode[];

  snapshot: Snapshot;

  /** Present when the set requires `prose`. */
  prose?: Prose;

  /** The file's exact text, present when the set requires `source`. */
  source?: string;

  /** Present when the set requires `front_matter`. */
  front_matter?: FrontMatter;
  data?: ParsedData;

  /** Configured matches in this snapshot, present only for sets requiring references. */
  references?: FileReferences;
  /** Present only for sets requiring declarations. */
  declarations?: Declarations;
}

model FileReferences {
  origin: ReferenceTarget;
  matches: ReferenceMatch[];
}

model ReferenceTarget {
  project: string;
  path: string;
  revision: string;
}

model ResolvedReference { kind: "resolved"; target: ReferenceTarget; }
model DirectoryReference { kind: "directory"; project: string; path: string; }
model MissingReference { kind: "missing"; reason: string; }
model AmbiguousReference { kind: "ambiguous"; candidates: ReferenceTarget[]; }
model UnavailableReference { kind: "unavailable"; reason: string; }

model ReferenceMatch {
  reference_type: string;
  /** Exact source bytes of the full regex match, including text outside id. */
  spelling: string;
  span: Span;
  /** Exact nonempty text of the named id capture. */
  id: string;
  /** Half-open UTF-8 byte range of id in the original file. */
  id_span: Span;
  resolution: ResolvedReference | DirectoryReference | MissingReference | AmbiguousReference | UnavailableReference;
}

/** What the host knows about one file of a set. */
model CollectedFile {
  /** The file's path, relative to the request's `root`. */
  path: string;

  /** `failed` when the host couldn't read the file, or its collect step failed. */
  status: "collected" | "failed";

  /** Why the file failed. */
  reason?: string;

  /**
   * The values that the collect step returned, in order. A finding names one by its
   * index. A failed file can still have some.
   */
  facts: unknown[];
}

model CollectedSet {
  /** Whether the host found and read every file, and each collect step succeeded. */
  complete: boolean;

  /** Every file of the set in path order, including those with no facts. */
  files: CollectedFile[];
}

/** Compare the facts of every file, after the last collect request. */
model CompareRequest extends ExportRequest {
  operation: "compare";

  /** Absolute path of the configuration's directory. */
  root: string;

  /** Each set by its name in the manifest. */
  sets: Record<CollectedSet>;
}

/** Render a completed run report. The report payload is opaque. */
model ReportRequest extends ExportRequest {
  operation: "report";
  report: Record<unknown>;
}

// ---- Result payloads: worker -> host ------------------------------------

model DependencyDeclaration {
  /** Comparison values by stable name. A null value means unknown. */
  values: Record<string | null>;
}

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
 * One machine-applicable edit: replace the text in `span` with `replacement`.
 * `span` addresses the decoded prose when the finding's location is `prose`, and
 * the source otherwise. The host maps prose edits to source bytes. An empty
 * `replacement` is a deletion; a zero-width span is an insertion.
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

/** A nonempty range of the request's `prose.text`. */
model ProseLocation {
  kind: "prose";
  span: Span;
}

/**
 * A nonempty range of the file's source. The rule must require `source`,
 * `front_matter` or `data`. A file-set fact can also use `references`.
 */
model SourceLocation {
  kind: "source";
  span: Span;
}

/**
 * The whole file, for a problem that no text shows, such as a wrong file name
 * or missing content. It works on an empty file.
 */
model FileLocation {
  kind: "file";
}

/** One rule finding. The location is required, so a lost span can't pass as a whole-file finding. */
model Finding {
  /** Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter. */
  code?: string;
  location: ProseLocation | SourceLocation | FileLocation;
  message: string;

  /** Optional machine-applicable remedy; absent when the rule only diagnoses. */
  fix?: Fix;
}

/** `check` result: every finding that one rule produced. */
model Checked {
  /** Complete external comparison keys. An empty record declares document locality. */
  dependencies?: DependencyDeclaration;
  /** Evaluation failures alongside findings from a partial check. */
  errors?: string[];
  /** Number of distinct targets this rule examined during this call. */
  @minValue(0)
  @maxValue(4294967295)
  targets_examined?: integer;
  findings: Finding[];
}

/** Evidence from this member's declaration projection. */
model DeclarationLocation {
  kind: "declaration";
  identity: string;
  fact: string;
}

/**
 * One fact that a rule collects from a file. Its value is any JSON value, which the
 * host sends to the compare step unchanged.
 */
model Fact {
  value: unknown;

  /** Where the fact is. A finding on a fact without one reports the whole file. */
  location?: ProseLocation | SourceLocation | DeclarationLocation;
}

/** `collect` result. */
model Collected {
  dependencies?: DependencyDeclaration;
  facts: Fact[];

  /**
   * Why the facts may not be all of them, such as a file that the rule can't parse.
   * An entry makes the set incomplete. The host can't tell a file that has no facts
   * from one that the rule couldn't read.
   */
  errors?: string[];
}

/** One fact of the compare request. */
model FactReference {
  kind: "fact";
  set: string;
  path: string;

  /** The fact's position in the file's `facts`. */
  @minValue(0)
  index: integer;
}

/** One whole file of the compare request, in any of its sets. */
model FileReference {
  kind: "file";
  path: string;
}

/** One finding of a file-set rule. It belongs to the file of its primary location. */
model SetFinding {
  /** Subject key from the comparison, when subjects are checked independently. */
  subject?: string;
  /** Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter. */
  code?: string;
  message: string;
  primary: FactReference | FileReference;

  /** Other facts and files that explain the finding. */
  related?: (FactReference | FileReference)[];

  /**
   * The sets that must be complete for the finding to hold. The host withholds it when
   * one isn't. Absent means every set of the rule.
   */
  requires_complete?: string[];
}

/** `compare` result. */
model Compared {
  dependencies?: DependencyDeclaration;
  /** Stable subjects actually checked. Omit only for a whole-set judgment. */
  subjects?: string[];
  /** Additional external inputs per checked subject, including clean subjects. */
  subject_dependencies?: Record<DependencyDeclaration>;
  /** Number of distinct targets this rule examined during this call. */
  @minValue(0)
  @maxValue(4294967295)
  targets_examined?: integer;
  /** Paths of members on which the comparison evaluated at least one target. */
  examined_files?: string[];
  findings: SetFinding[];

  /** What the rule couldn't decide. The rule is incomplete, and its findings stay. */
  errors?: string[];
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
  /** Complete external comparison keys. An empty record declares document locality. */
  dependencies?: DependencyDeclaration;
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
  protocol: 2;

  /** The number of the request that this answers. */
  @minValue(1)
  request: integer;

  /** The export that this answers for. */
  export: string;

  id: string;
  version: string;
}

model CheckResponse extends Response {
  result: Checked;
}

model CollectResponse extends Response {
  result: Collected;
}

model CompareResponse extends Response {
  result: Compared;
}

model EnumerateResponse extends Response {
  result: Enumerated;
}

model FetchResponse extends Response {
  result: Fetched;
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
  text: string;
  top_level: boolean;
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


/** How a document spells an address. */
enum EmailAddressForm { autolink: "autolink", mailto: "mailto", text: "text" }
/** Whether an address is in text for a reader or in code. */
enum EmailAddressContext { prose: "prose", code: "code" }
/** One address, decoded and without `mailto:` or its query. */
model EmailAddressFact {
  id: string;
  address: string;
  form: EmailAddressForm;
  context: EmailAddressContext;

  /** Whether the syntax is valid. This doesn't show that the mailbox exists. */
  valid: boolean;

  /** The link, `href` attribute, or text in the original source. */
  span: Span;
}

/** Email addresses in document order. Each of `outcomes` names the line and column
 * of a part whose addresses the host couldn't read. */
model EmailAddresses {
  source: SourceIdentity;
  identity: string;
  capability: "omnicaliber/email-addresses@1";
  snapshot: Snapshot;

  complete: boolean;
  addresses: EmailAddressFact[];
  outcomes: ExtractionOutcome[];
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
model InputCheckRequest extends ExportRequest {
  operation: "check-inputs@1";
  plan?: string;
  inputs: Record<HeadingFacts | EmailAddresses | StructuredFields | StructuredRecords | CodeComments | Declarations | RelationshipFacts | DependencyFacts | CodeDiagnostics | MappedProse | SourceText>;
}

/** Echo every supplied projection, including for zero findings. */
model InputIdentity {
  identity: string;
  capability: "omnicaliber/code-diagnostics@1" | "omnicaliber/code-dependencies@1" | "omnicaliber/structured-records@1" | "omnicaliber/source-text@1" | "omnicaliber/mapped-prose@1" | "omnicaliber/relationships@1" | "omnicaliber/headings@1" | "omnicaliber/email-addresses@1" | "omnicaliber/structured-fields@1" | "omnicaliber/code-comments@1" | "omnicaliber/declarations@1";
  snapshot: Snapshot;
}
model InputReference {
  span?: Span;
  input: string;
  identity: string;
  fact: string;
}
model InputFinding {
  /** Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter. */
  code?: string;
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
model SourceText {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: "omnicaliber/source-text@1";
  complete: boolean;
  text: string;
}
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
  /** Number of distinct targets this rule examined during this call. */
  @minValue(0)
  @maxValue(4294967295)
  targets_examined?: integer;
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
model InputPlanRequest extends ExportRequest {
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
model ExtractCommentsRequest extends ExportRequest {
  operation: "extract-comments@1";
  source: string;
  snapshot: Snapshot;
}
model DocumentComments {
  supported: boolean;
  spans: CommentSpan[];
  errors: string[];
}
model CommentSpan {
  span: Span;
  context: Span | null;
  context_complete: boolean;
  documentation: boolean;
}
model CodeComment {
  span: Span;
  fragments: MappedText[];
  context: Span | null;
  context_complete: boolean;
  documentation: boolean;
}
model ExtractedComments {
  /** Complete external comparison keys. An empty record declares document locality. */
  dependencies?: DependencyDeclaration;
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
model ExtractDeclarationsRequest extends ExportRequest {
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
/** One occurrence in a TypeScript or Python initializer. Parent IDs refer to earlier parts. */
model LiteralPart {
  id: string;
  parent?: string;
  key?: string;
  key_id?: string;
  computed_key_id?: string;
  computed_key_text?: string;
  computed_key_reference?: string;
  kind: "array" | "object" | "set" | "leaf" | "spread";
  /** Leaves include a reason when their value is unknown. */
  value?: DeclarationValue;
  /** A bare or dotted name, without binding resolution. */
  reference?: string;
}
/** Host-validated declaration evidence for rules. */
model DeclarationFact {
  /** Initializer syntax in preorder, including the root. */
  parts?: LiteralPart[];
  /** An update exposes its right operand separately from the unknown result. */
  operator?: string;
  operand?: LiteralPart[];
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
model ExtractDependenciesRequest extends ExportRequest {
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
model ExtractCodeDiagnosticsRequest extends ExportRequest {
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
