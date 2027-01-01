/* eslint-disable */

export type ExportRequest = Request & {
  /**
   * Exported adapter, fetcher, rule, or reporter name within the worker.
   */
  export: string;
  options: RecordUnknown;
};
export type FetchRequest = ExportRequest & {
  operation: 'fetch';
  url: string;
};
export type EnumerateRequest = ExportRequest & {
  operation: 'enumerate';
  url: string;
};
export type AdaptRequest = ExportRequest & {
  operation: 'adapt';
  source: string;
  snapshot: Snapshot;
};
export type CheckRequest = Request & {
  cache_reply?: CacheReply;
  /**
   * The host offers local storage for this check.
   */
  cache_enabled?: boolean;
  operation: 'check';
  /**
   * Absolute path of the configuration's directory.
   */
  root: string;
  /**
   * The checked file's path, relative to `root` and separated by `/`. It's
   * absolute when the file is outside `root`, so joining it to `root` always
   * names the file. Symbolic links aren't resolved. Absent for standard input.
   */
  path?: string;
  /**
   * Present with source when the manifest requests `markdown_tree@1`.
   */
  markdown_tree?: MarkdownNode[];
  snapshot: Snapshot;
  prose?: Prose;
  /**
   * The file's exact text, present when the rules require `source`.
   */
  source?: string;
  comment_spans?: DocumentComments;
  front_matter?: FrontMatter;
  data?: ParsedData;
  /**
   * Rules that require the same inputs.
   *
   * @minItems 1
   */
  checks: [RuleCheck, ...RuleCheck[]];
};
export type CollectRequest = ExportRequest & {
  operation: 'collect';
  /**
   * The manifest's name for the set that the file is in.
   */
  set: string;
  /**
   * Absolute path of the configuration's directory.
   */
  root: string;
  /**
   * The file's path, relative to `root` and separated by `/`.
   */
  path: string;
  /**
   * Present with source when the manifest requests `markdown_tree@1`.
   */
  markdown_tree?: MarkdownNode[];
  snapshot: Snapshot;
  prose?: Prose;
  /**
   * The file's exact text, present when the set requires `source`.
   */
  source?: string;
  front_matter?: FrontMatter;
  data?: ParsedData;
  references?: FileReferences;
  declarations?: Declarations;
};
export type DeclarationKind = 'constant' | 'static' | 'variable' | 'key';
export type DeclarationValue = StringValue | NumberValue | BooleanValue | NullValue | NotEvaluableValue;
export type CompareRequest = ExportRequest & {
  operation: 'compare';
  /**
   * Absolute path of the configuration's directory.
   */
  root: string;
  sets: RecordCollectedSet;
};
export type ReportRequest = ExportRequest & {
  operation: 'report';
  report: RecordUnknown;
};
export type FixSafety = 'safe' | 'unsafe' | 'display';
export type CheckResponse = Response & {
  result: Checked;
};
export type CollectResponse = Response & {
  result: Collected;
};
export type CompareResponse = Response & {
  result: Compared;
};
export type EnumerateResponse = Response & {
  result: Enumerated;
};
export type FetchResponse = Response & {
  result: Fetched;
};
export type AdaptResponse = Response & {
  result: Adapted;
};
export type ReportResponse = Response & {
  result: ReportResult;
};
export type ErrorResponse = Response & {
  error: string;
};
export type EmailAddressForm = 'autolink' | 'mailto' | 'text';
export type EmailAddressContext = 'prose' | 'code';
export type InputCheckRequest = ExportRequest & {
  operation: 'check-inputs@1';
  plan?: string;
  inputs: {
    [k: string]:
      | HeadingFacts
      | EmailAddresses
      | StructuredFields
      | StructuredRecords
      | CodeComments
      | Declarations
      | RelationshipFacts
      | DependencyFacts
      | CodeDiagnostics
      | MappedProse
      | SourceText;
  };
};
export type InputCheckResponse = Response & {
  result: InputsChecked;
};
export type InputPlanRequest = ExportRequest & {
  operation: 'plan-inputs@1';
  request_identity: string;
  snapshot: Snapshot;
  capabilities: FactCapability[];
  limits: PlanLimits;
  sources: RecordAvailableSource;
};
export type InputPlanResponse = Response & {
  result: InputsPlanned;
};
export type ExtractCommentsRequest = ExportRequest & {
  operation: 'extract-comments@1';
  source: string;
  snapshot: Snapshot;
};
export type ExtractCommentsResponse = Response & {
  result: ExtractedComments;
};
export type ExtractDeclarationsRequest = ExportRequest & {
  operation: 'extract-declarations@1';
  source: string;
  snapshot: Snapshot;
};
export type ExtractDeclarationsResponse = Response & {
  result: ExtractedDeclarations;
};
export type ExtractDependenciesRequest = ExportRequest & {
  operation: 'extract-dependencies@1';
  request_identity: string;
  files: RecordDependencySource;
  terminals: string[];
};
export type ExtractDependenciesResponse = Response & {
  result: ExtractedDependencies;
};
export type ExtractCodeDiagnosticsRequest = ExportRequest & {
  operation: 'extract-code-diagnostics@1';
  request_identity: string;
  files: RecordDependencySource;
  terminals: string[];
};
export type ExtractCodeDiagnosticsResponse = Response & {
  result: ExtractedCodeDiagnostics;
};

export interface Span {
  /**
   * Inclusive start, as a UTF-8 byte offset.
   */
  start: number;
  /**
   * Exclusive end, as a UTF-8 byte offset.
   */
  end: number;
}
export interface Snapshot {
  /**
   * Lowercase hex SHA-256 of the captured bytes.
   */
  digest: string;
  /**
   * Length of the captured bytes.
   */
  byte_length: number;
}
export interface Prose {
  text: string;
  /**
   * Word count of the decoded prose.
   */
  words: number;
}
export interface DataLocation {
  /**
   * A JSON Pointer into the decoded input, such as `/tags/0`.
   */
  pointer: string;
  key?: Span;
  value?: Span;
}
export interface FrontMatter {
  /**
   * The decoded fields. Empty front matter has no fields, and a document without
   * front matter has `null`. The order of a JSON object's keys has no meaning, so
   * use `locations` for the order in the source.
   */
  fields: RecordUnknown | null;
  /**
   * Every field and list item in source order, each before the ones inside it.
   */
  locations: DataLocation[];
}
export interface RecordUnknown {
  [k: string]: unknown;
}
export interface ParsedData {
  value: unknown;
  /**
   * Root first, then fields and list items in source order.
   */
  locations: DataLocation[];
}
export interface Request {
  /**
   * Protocol version; always 2 for this schema.
   */
  protocol: 2;
  /**
   * Numbers this process's requests from 1. Every response repeats it.
   */
  request: number;
  /**
   * Discriminator property for Request.
   */
  operation: string;
}
export interface ListedResource {
  id: string;
  url: string;
  revision: string;
  evidence?: Fetched;
}
export interface Fetched {
  id: string;
  scope: string;
  artifacts: FetchedArtifact[];
  errors: string[];
}
export interface FetchedArtifact {
  name: string;
  format: 'md' | 'txt' | 'json' | 'html';
  content: string;
}
export interface Enumerated {
  scope: string;
  items: ListedResource[];
  errors: string[];
}
export interface RuleCheck {
  /**
   * Exported rule name within the worker.
   */
  export: string;
  options: RecordUnknown;
}
export interface CacheCall {
  operation: 'cache@1';
  id: string;
  action: 'get' | 'put' | 'invalidate';
  source: string;
  revision: string;
  ttl_seconds: number;
  value?: string;
}
export interface CacheResult {
  status: string;
  age_seconds?: number;
  value?: string;
}
export interface CacheReply {
  id: string;
  result: CacheResult;
}
export interface MarkdownNode {
  kind:
    | 'document'
    | 'table'
    | 'table_head'
    | 'table_row'
    | 'table_cell'
    | 'paragraph'
    | 'heading'
    | 'block_quote'
    | 'list'
    | 'item'
    | 'fenced_code'
    | 'indented_code'
    | 'html_block'
    | 'footnote_definition'
    | 'emphasis'
    | 'strong'
    | 'link'
    | 'image'
    | 'text'
    | 'inline_code'
    | 'html'
    | 'inline_html'
    | 'footnote_reference'
    | 'soft_break'
    | 'hard_break'
    | 'thematic_break';
  span: Span;
  parent?: number;
  level?: number;
  /**
   * Decoded target on every link and image, including empty destinations.
   */
  destination?: string;
  definition_span?: Span;
  link_kind?: 'inline' | 'reference' | 'collapsed' | 'shortcut' | 'autolink' | 'email';
}
export interface DocumentComments {
  supported: boolean;
  spans: CommentSpan[];
  errors: string[];
}
export interface CommentSpan {
  span: Span;
  context: Span | null;
  context_complete: boolean;
  documentation: boolean;
}
export interface FileReferences {
  origin: ReferenceTarget;
  matches: ReferenceMatch[];
}
export interface ReferenceTarget {
  project: string;
  path: string;
  revision: string;
}
export interface ReferenceMatch {
  reference_type: string;
  /**
   * Exact source bytes of the full regex match, including text outside id.
   */
  spelling: string;
  span: Span;
  /**
   * Exact nonempty text of the named id capture.
   */
  id: string;
  id_span: Span;
  resolution: ResolvedReference | DirectoryReference | MissingReference | AmbiguousReference | UnavailableReference;
}
export interface ResolvedReference {
  kind: 'resolved';
  target: ReferenceTarget;
}
export interface DirectoryReference {
  kind: 'directory';
  project: string;
  path: string;
}
export interface MissingReference {
  kind: 'missing';
  reason: string;
}
export interface AmbiguousReference {
  kind: 'ambiguous';
  candidates: ReferenceTarget[];
}
export interface UnavailableReference {
  kind: 'unavailable';
  reason: string;
}
export interface Declarations {
  source: SourceIdentity;
  identity: string;
  capability: 'omnicaliber/declarations@1';
  snapshot: Snapshot;
  complete: boolean;
  errors: string[];
  declarations: DeclarationFact[];
}
export interface SourceIdentity {
  role: string;
  path: string;
}
export interface DeclarationFact {
  /**
   * Initializer syntax in preorder, including the root.
   */
  parts?: LiteralPart[];
  /**
   * An update exposes its right operand separately from the unknown result.
   */
  operator?: string;
  operand?: LiteralPart[];
  /**
   * Evidence for the whole declaration.
   */
  id: string;
  name: string;
  kind: DeclarationKind;
  value: DeclarationValue;
  /**
   * Evidence for the value expression, when one exists.
   */
  value_id?: string;
  /**
   * Leading comment text joined with newlines, with evidence, when present.
   */
  comment?: string;
  comment_id?: string;
}
export interface LiteralPart {
  id: string;
  parent?: string;
  key?: string;
  key_id?: string;
  computed_key_id?: string;
  computed_key_text?: string;
  computed_key_reference?: string;
  kind: 'array' | 'object' | 'set' | 'leaf' | 'spread';
  /**
   * Leaves include a reason when their value is unknown.
   */
  value?: StringValue | NumberValue | BooleanValue | NullValue | NotEvaluableValue;
  /**
   * A bare or dotted name, without binding resolution.
   */
  reference?: string;
}
export interface StringValue {
  kind: 'string';
  value: string;
}
export interface NumberValue {
  kind: 'number';
  value: string;
}
export interface BooleanValue {
  kind: 'boolean';
  value: boolean;
}
export interface NullValue {
  kind: 'null';
}
export interface NotEvaluableValue {
  kind: 'not-evaluable';
  reason: string;
}
export interface CollectedFile {
  /**
   * The file's path, relative to the request's `root`.
   */
  path: string;
  /**
   * `failed` when the host couldn't read the file, or its collect step failed.
   */
  status: 'collected' | 'failed';
  /**
   * Why the file failed.
   */
  reason?: string;
  /**
   * The values that the collect step returned, in order. A finding names one by its
   * index. A failed file can still have some.
   */
  facts: unknown[];
}
export interface CollectedSet {
  /**
   * Whether the host found and read every file, and each collect step succeeded.
   */
  complete: boolean;
  /**
   * Every file of the set in path order, including those with no facts.
   */
  files: CollectedFile[];
}
export interface RecordCollectedSet {
  [k: string]: CollectedSet;
}
export interface DependencyDeclaration {
  /**
   * Comparison values by stable name. A null value means unknown.
   */
  values: {
    [k: string]: string | null;
  };
}
export interface Edit {
  span: Span;
  replacement: string;
}
export interface Fix {
  safety: FixSafety;
  edits: Edit[];
}
export interface ProseLocation {
  kind: 'prose';
  span: Span;
}
export interface SourceLocation {
  kind: 'source';
  span: Span;
}
export interface FileLocation {
  kind: 'file';
}
export interface Finding {
  /**
   * Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter.
   */
  code?: string;
  location: ProseLocation | SourceLocation | FileLocation;
  message: string;
  fix?: Fix;
}
export interface Checked {
  /**
   * Complete external comparison keys. An empty record declares document locality.
   */
  dependencies?: {
    /**
     * Comparison values by stable name. A null value means unknown.
     */
    values: {
      [k: string]: string | null;
    };
  };
  /**
   * Evaluation failures alongside findings from a partial check.
   */
  errors?: string[];
  /**
   * Number of distinct targets this rule examined during this call.
   */
  targets_examined?: number;
  findings: Finding[];
}
export interface DeclarationLocation {
  kind: 'declaration';
  identity: string;
  fact: string;
}
export interface Fact {
  value: unknown;
  /**
   * Where the fact is. A finding on a fact without one reports the whole file.
   */
  location?: ProseLocation | SourceLocation | DeclarationLocation;
}
export interface Collected {
  dependencies?: DependencyDeclaration;
  facts: Fact[];
  /**
   * Why the facts may not be all of them, such as a file that the rule can't parse.
   * An entry makes the set incomplete. The host can't tell a file that has no facts
   * from one that the rule couldn't read.
   */
  errors?: string[];
}
export interface FactReference {
  kind: 'fact';
  set: string;
  path: string;
  /**
   * The fact's position in the file's `facts`.
   */
  index: number;
}
export interface FileReference {
  kind: 'file';
  path: string;
}
export interface SetFinding {
  /**
   * Subject key from the comparison, when subjects are checked independently.
   */
  subject?: string;
  /**
   * Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter.
   */
  code?: string;
  message: string;
  primary: FactReference | FileReference;
  /**
   * Other facts and files that explain the finding.
   */
  related?: (FactReference | FileReference)[];
  /**
   * The sets that must be complete for the finding to hold. The host withholds it when
   * one isn't. Absent means every set of the rule.
   */
  requires_complete?: string[];
}
export interface Compared {
  dependencies?: DependencyDeclaration;
  /**
   * Stable subjects actually checked. Omit only for a whole-set judgment.
   */
  subjects?: string[];
  subject_dependencies?: RecordDependencyDeclaration;
  /**
   * Number of distinct targets this rule examined during this call.
   */
  targets_examined?: number;
  /**
   * Paths of members on which the comparison evaluated at least one target.
   */
  examined_files?: string[];
  findings: SetFinding[];
  /**
   * What the rule couldn't decide. The rule is incomplete, and its findings stay.
   */
  errors?: string[];
}
export interface RecordDependencyDeclaration {
  [k: string]: DependencyDeclaration;
}
export interface MappedText {
  text: string;
  span: Span;
}
export interface Adapted {
  /**
   * Complete external comparison keys. An empty record declares document locality.
   */
  dependencies?: {
    /**
     * Comparison values by stable name. A null value means unknown.
     */
    values: {
      [k: string]: string | null;
    };
  };
  snapshot: unknown;
  /**
   * Fragments in document order; `null` marks a block separator.
   */
  fragments: (MappedText | null)[];
}
export interface ReportResult {
  text: string;
}
export interface Response {
  protocol: 2;
  /**
   * The number of the request that this answers.
   */
  request: number;
  /**
   * The export that this answers for.
   */
  export: string;
  id: string;
  version: string;
}
export interface HeadingFact {
  text: string;
  top_level: boolean;
  id: string;
  scope: string;
  level: number;
  span: Span;
}
export interface AvailableSource {
  path: string;
  capabilities: string[];
}
export interface HeadingFacts {
  source: SourceIdentity;
  /**
   * SHA-256 of the canonical host payload before adding this identity.
   */
  identity: string;
  capability: 'omnicaliber/headings@1';
  snapshot: Snapshot;
  complete: true;
  headings: HeadingFact[];
}
export interface EmailAddressFact {
  id: string;
  address: string;
  form: EmailAddressForm;
  context: EmailAddressContext;
  /**
   * Whether the syntax is valid. This doesn't show that the mailbox exists.
   */
  valid: boolean;
  span: Span;
}
export interface EmailAddresses {
  source: SourceIdentity;
  identity: string;
  capability: 'omnicaliber/email-addresses@1';
  snapshot: Snapshot;
  complete: boolean;
  addresses: EmailAddressFact[];
  outcomes: ExtractionOutcome[];
}
export interface ExtractionOutcome {
  target: string;
  status: 'failed' | 'inconclusive';
  reason: string;
}
export interface DecimalValue {
  kind: 'decimal';
  value: string;
}
export interface MissingValue {
  kind: 'missing';
}
export interface FieldLocation {
  pointer: string;
  span: Span;
  coarse: boolean;
}
export interface ScalarField {
  id: string;
  selector: string;
  value: StringValue | DecimalValue | BooleanValue | NullValue | MissingValue;
  location?: FieldLocation;
}
export interface StructuredFields {
  source: SourceIdentity;
  /**
   * Includes selectors and aliases, so different projections have different identities.
   */
  identity: string;
  capability: 'omnicaliber/structured-fields@1';
  snapshot: Snapshot;
  complete: true;
  fields: ScalarField[];
}
export interface ProjectedRecord {
  id: string;
  pointer: string;
  fields: RecordString;
  errors: string[];
}
export interface RecordString {
  [k: string]: string;
}
export interface StructuredRecords {
  source: SourceIdentity;
  identity: string;
  capability: 'omnicaliber/structured-records@1';
  snapshot: Snapshot;
  complete: true;
  selector: string;
  /**
   * @maxItems 256
   */
  records: ProjectedRecord[];
  fields: ScalarField[];
  errors: string[];
}
export interface CodeComments {
  source: SourceIdentity;
  identity: string;
  capability: 'omnicaliber/code-comments@1';
  snapshot: Snapshot;
  complete: boolean;
  errors: string[];
  comments: CommentFact[];
}
export interface CommentFact {
  id: string;
  text: string;
  context_id?: string;
  context: string;
  context_complete: boolean;
  documentation: boolean;
}
export interface RelationshipFacts {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: 'omnicaliber/relationships@1';
  selection: GraphRequest;
  scope: string;
  complete: boolean;
  declarations: RecordRelationshipDeclaration;
  nodes: RelationshipNode[];
  edges: RelationshipEdge[];
  outcomes: ExtractionOutcome[];
}
export interface GraphRequest {
  scope: string;
  kinds: string[];
}
export interface RecordRelationshipDeclaration {
  [k: string]: RelationshipDeclaration;
}
export interface RelationshipDeclaration {
  kind: string;
  owner: string;
  revision: string;
  source_role: string;
  target_role: string;
  attributes_schema: RecordUnknown;
  assertion_shape: string;
  coverage_contract: string;
}
export interface RelationshipNode {
  id: string;
  role: string;
  attributes: RecordUnknown;
  evidence: string;
  absence_complete: boolean;
}
export interface RelationshipEdge {
  source: string;
  target: string;
  kind: string;
  evidence: string;
}
export interface DependencyFacts {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: 'omnicaliber/code-dependencies@1';
  complete: boolean;
  coverage: string;
  extraction: RecordUnknown;
  nodes: DependencyNode[];
  edges: RelationshipEdge[];
  outcomes: ExtractionOutcome[];
}
export interface DependencyNode {
  id: string;
  file?: string;
  kind: 'module' | 'stdlib' | 'terminal' | 'unresolved';
}
export interface CodeDiagnostics {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: 'omnicaliber/code-diagnostics@1';
  complete: boolean;
  coverage: string;
  extraction: RecordUnknown;
  diagnostics: DiagnosticFact[];
  outcomes: ExtractionOutcome[];
}
export interface DiagnosticFact {
  id: string;
  message: string;
}
export interface MappedProse {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: 'omnicaliber/mapped-prose@1';
  representation: Snapshot;
  extraction: RecordUnknown;
  format: string;
  provider: string;
  complete: boolean;
  segments: ProseSegment[];
  outcomes: ExtractionOutcome[];
}
export interface ProseSegment {
  id: string;
  text: string;
  span: Span;
  confidence?: number;
}
export interface SourceText {
  source: SourceIdentity;
  identity: string;
  snapshot: Snapshot;
  capability: 'omnicaliber/source-text@1';
  complete: boolean;
  text: string;
}
export interface InputIdentity {
  identity: string;
  capability:
    | 'omnicaliber/code-diagnostics@1'
    | 'omnicaliber/code-dependencies@1'
    | 'omnicaliber/structured-records@1'
    | 'omnicaliber/source-text@1'
    | 'omnicaliber/mapped-prose@1'
    | 'omnicaliber/relationships@1'
    | 'omnicaliber/headings@1'
    | 'omnicaliber/email-addresses@1'
    | 'omnicaliber/structured-fields@1'
    | 'omnicaliber/code-comments@1'
    | 'omnicaliber/declarations@1';
  snapshot: Snapshot;
}
export interface InputReference {
  span?: Span;
  input: string;
  identity: string;
  fact: string;
}
export interface InputFinding {
  /**
   * Stable identifier within the rule. Use ASCII letters, digits, underscores and hyphens, starting with a letter.
   */
  code?: string;
  /**
   * @minItems 1
   */
  facts: [InputReference, ...InputReference[]];
  message: string;
}
export interface TargetOutcome {
  input: string;
  identity: string;
  target: string;
  status: 'failed' | 'inconclusive';
  reason: string;
}
export interface InputsChecked {
  /**
   * Number of distinct targets this rule examined during this call.
   */
  targets_examined?: number;
  outcomes?: TargetOutcome[];
  /**
   * Evaluation failures make the rule incomplete without discarding valid findings.
   */
  errors?: string[];
  plan?: string;
  inputs: RecordInputIdentity;
  findings: InputFinding[];
}
export interface RecordInputIdentity {
  [k: string]: InputIdentity;
}
export interface FactCapability {
  capability: string;
  supported: boolean;
  selection: string;
}
export interface PlanLimits {
  inputs: number;
  fields: number;
  selector_bytes: number;
  name_bytes: number;
}
export interface RecordAvailableSource {
  [k: string]: AvailableSource;
}
export interface PlannedInput {
  records?: string;
  graph?: GraphRequest;
  source?: string;
  name: string;
  capability: string;
  fields: RecordString;
}
export interface InputsPlanned {
  request_identity: string;
  /**
   * @minItems 1
   * @maxItems 32
   */
  requests: [PlannedInput, ...PlannedInput[]];
}
export interface DecisionCall {
  operation: 'decide@1';
  /**
   * Unique within this check. Billing identity comes from the host.
   */
  id: string;
  /**
   * Text evidence, never provider credentials.
   */
  state: string;
  questions: RecordString;
}
export interface DecisionResult {
  model: string;
  answers: RecordFloat;
}
export interface RecordFloat {
  [k: string]: number;
}
export interface DecisionReply {
  id: string;
  result?: DecisionResult;
  error?: string;
}
export interface CodeComment {
  span: Span;
  fragments: MappedText[];
  context: Span | null;
  context_complete: boolean;
  documentation: boolean;
}
export interface ExtractedComments {
  /**
   * Complete external comparison keys. An empty record declares document locality.
   */
  dependencies?: {
    /**
     * Comparison values by stable name. A null value means unknown.
     */
    values: {
      [k: string]: string | null;
    };
  };
  snapshot: Snapshot;
  comments: CodeComment[];
  errors: string[];
}
export interface SourceDeclaration {
  /**
   * Declared name; configuration keys use dotted key paths.
   */
  name: string;
  kind: DeclarationKind;
  span: Span;
  name_span: Span;
  value_span: Span | null;
  value: DeclarationValue;
  /**
   * Literal body text of the comments directly above the declaration.
   */
  leading_comments: MappedText[];
}
export interface ExtractedDeclarations {
  snapshot: Snapshot;
  declarations: SourceDeclaration[];
  errors: string[];
}
export interface DependencySource {
  source: string;
  snapshot: Snapshot;
}
export interface RecordDependencySource {
  [k: string]: DependencySource;
}
export interface DependencyImport {
  source: string;
  target: string;
  file: string;
  span: Span;
  kind: 'runtime' | 'type-only';
}
export interface ExtractedDependencies {
  request_identity: string;
  producer: string;
  scanned: string[];
  nodes: DependencyNode[];
  imports: DependencyImport[];
  outcomes: ExtractionOutcome[];
}
export interface CodeDiagnostic {
  file: string;
  span: Span;
  message: string;
}
export interface ExtractedCodeDiagnostics {
  request_identity: string;
  producer: string;
  coverage: string;
  scanned: string[];
  diagnostics: CodeDiagnostic[];
  outcomes: ExtractionOutcome[];
}
