import type { Extraction, Score } from './live/types';
export interface RunOptions {
  path?: string;
  baseline?: string;
  generate_baseline?: boolean;
  extracted_text?: boolean;
  project?: {
    complete?: boolean;
    site_routes?: {
      prefix: string;
      source: string;
      extensions?: string[];
      landing_page?: string;
    }[];
    duplicate?: boolean;
    binary_files?: Record<string, string>;
  };
  // Other loaded files by slash-separated path.
  files?: Record<string, string>;
  checked_peers?: string[];
}
export type RuleId = string;
export type RuleService =
  | 'decision-model'
  | 'web-search'
  | 'url-retrieval'
  | 'issue-states'
  | 'project-files'
  | 'document-review';
export interface CatalogRule {
  suite: string;
  maturity: 'preview' | 'stable';
  maintainer: string;
  attribution: string;
  id: RuleId;
  analysis: string;
  options_schema: Record<string, unknown>;
  services: RuleService[];
  severity: 'error' | 'warning' | 'info';
  summary: string;
  supports_confidence_threshold: boolean;
  supports_comment_bodies: boolean;
  on_by_default: boolean;
  availability: { available: boolean; reason?: string };
}
export interface Config {
  structured?: { front_matter_fields: string[] };
  rules: Partial<
    Record<
      RuleId,
      {
        enabled?: boolean;
        severity?: 'error' | 'warning' | 'info';
        confidence_threshold?: number;
        options?: Record<string, unknown>;
      }
    >
  >;
  decisions: {
    model: string;
    concurrency: number;
    max_retries: number;
    timeout_seconds: number;
  };
}
export interface Assumptions {
  source: string;
  budget_usd: number;
  models: Record<
    string,
    {
      per_request: number;
      input_per_million: number;
      output_per_million: number;
      bytes_per_token: number;
      output_tokens: number;
    }
  >;
}
export interface Finding {
  producer: { runner: 'browser' };
  rule_id: RuleId;
  related?: { start: number; end: number }[];
  related_locations?: RelatedLocation[];
  structured?: { field_pointer: string; coarse: boolean };
  finding_code: string | null;
  message: string;
  severity: string;
  accepted: boolean;
  low_confidence: boolean;
  line: number;
  column: number;
  utf16: { start: number; end: number };
}
export interface SourceLocation {
  line: number;
  column: number;
  utf16: SourceRange;
  related?: SourceRange[];
}
// Evidence elsewhere. Only references into another file have a path.
export interface RelatedLocation {
  CrossArtifact?: {
    artifact: { path: string };
    // UTF-8 byte offsets in that file.
    anchor: SourceRange | null;
  };
}
// A check, or one target of it, that ended without a pass or a finding.
export interface Unresolved {
  rule_id: RuleId | null;
  stage: string;
  status: 'failed' | 'inconclusive';
  message: string;
  detail: string | null;
  related_locations: RelatedLocation[];
  location: SourceLocation | null;
}
export interface LintResult {
  engine_version: string;
  baseline?: unknown;
  baseline_error?: string | null;
  findings: Finding[];
  errors: string[];
  unresolved: Unresolved[];
  coverage: {
    rule_id: RuleId;
    status: 'not_run' | 'planned' | 'incomplete' | 'completed';
  }[];
  rules: { id: RuleId; summary: string; rationale: string }[];
  accounting?: Record<string, unknown>;
  overlay: { captures: OverlayCapture[] };
}
export interface SourceFile {
  id: number;
  name: string;
  source: string;
  kind: 'text' | 'records' | 'documents' | 'images' | 'audio' | 'relationships';
  format?: string;
  blob?: File;
  project?: RunOptions['project'];
  reference?: string;
}
export interface MediaResult {
  text: string;
  extraction?: Extraction;
  scores?: Score[];
  model?: string;
  snapshot: string;
  notes: string[];
}
export interface FileResult {
  id: number;
  skipped?: string[];
  // Why no check started on this file, which isn't a failure.
  notRun?: string;
  result?: LintResult;
  media?: MediaResult;
  error?: string;
}
export interface Settings {
  structured?: Config['structured'];
  enabled: RuleId[];
  options: Record<RuleId, string>;
  policies: Record<
    RuleId,
    { severity?: 'error' | 'warning' | 'info'; confidence_threshold?: number }
  >;
  model: string;
  budget: number;
  price: number;
}
export type DecisionTransport = (body: unknown) => {
  cancel: () => void;
  response: Promise<{
    head: { status: number; retry_after: string | null };
    body: () => Promise<string>;
  }>;
};
export type WorkerRequest =
  | { type: 'cancel' }
  | { id: number; type: 'catalog' }
  | { id: number; type: 'validate'; options: Record<string, string> }
  | {
      id: number;
      type: 'local' | 'extracted' | 'records';
      format?: string;
      source: string;
      config: Config;
      options?: RunOptions;
    }
  | {
      id: number;
      type: 'remote' | 'plan';
      source: string;
      config: Config;
      options?: RunOptions;
      assumptions: Assumptions;
      key: string;
    };
export type WorkerResponse =
  | { id: number; catalog: CatalogRule[] }
  | { id: number; validation: Record<string, string> }
  | { id: number; result: LintResult }
  | { id: number; error: string };

export type RunRequest = Exclude<WorkerRequest, { type: 'cancel' }>;
export type RequestInput =
  | Omit<Extract<RunRequest, { type: 'local' | 'extracted' | 'records' }>, 'id'>
  | Omit<Extract<RunRequest, { type: 'remote' | 'plan' }>, 'id'>
  | { type: 'catalog' }
  | { type: 'validate'; options: Record<string, string> };

export interface SourceRange {
  start: number;
  end: number;
}
export interface Concept {
  origin: string;
  parent?: string | null;
  id: string;
  kind: string;
  label: string;
  status: string;
  verification: string;
  error: string | null;
  properties: Record<string, unknown>;
  spans: SourceRange[];
  utf16: SourceRange[];
  evidence: unknown[];
}
export interface OverlayCapture {
  extraction: string;
  scope: string;
  suppressed_candidates: number;
  errors: string[];
  concepts: Concept[];
}
