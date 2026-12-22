import { createRequire } from 'node:module';
import path from 'node:path';
import type { Document } from './document.ts';
import {
  type BuiltinRule,
  builtinRuleId,
  builtinRuleOptions,
  type Rule,
} from './rules.ts';

const require = createRequire(import.meta.url);
const native = require('../native.node') as {
  ruleCatalog(): string;
  finishRun(
    request: string,
    baseline: string | undefined,
    generate: boolean,
  ): string;
  checkFile(
    data: Uint8Array,
    config: string,
    configDir: string,
    path: string,
    format: string | undefined,
    baseline: string | undefined,
    generate: boolean,
    allowConfigCommands: boolean,
  ): string;
};

// Rust evaluates built-in handles and owns evidence, baseline matching, and the gate.
// Custom rule callbacks run once here.
export function run(
  document: Document,
  rules: Readonly<Record<string, Rule | BuiltinRule>>,
  options: {
    path: string;
    baseline?: string;
    generateBaseline?: boolean;
    semantics?: string;
    revision?: unknown;
  },
): RunResult {
  const entries = Object.entries(rules);
  for (const [id, rule] of entries) {
    if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(id)) {
      throw new Error(`rule identity must use canonical owner/name: ${id}`);
    }
    if (id.startsWith('builtin/')) {
      throw new Error(`obsolete first-party rule identity: ${id}`);
    }
    const builtin = builtinRuleId(rule);
    if (
      builtin !== id &&
      (builtin !== undefined || id.startsWith('omnicaliber/'))
    ) {
      throw new Error(
        `the omnicaliber scope is reserved for SDK-owned rule handles: ${id}`,
      );
    }
  }
  const custom = entries.filter(
    ([, rule]) => builtinRuleId(rule) === undefined,
  );
  const checks = custom.map(([id, rule]) => {
    const findings = [];
    const failures: string[] = [];
    try {
      // Subclassed handles carry no provenance; without check they fail here.
      for (const finding of (rule as Rule).check(document)) {
        try {
          if (
            finding.confidence != null &&
            !Number.isFinite(finding.confidence)
          ) {
            throw new Error('confidence must be finite');
          }
          const frequency = finding.frequency;
          const locations = frequency?.locations ?? [finding.location];
          const captured = {
            message: finding.message,
            severity: finding.severity,
            confidence: finding.confidence,
            finding_code: finding.findingCode,
            spans: locations.map(({ start, end }) => ({ start, end })),
            frequency: frequency && {
              count: frequency.count,
              words: frequency.words,
              rate: frequency.per1000Words,
              per: 1000,
              maximum: frequency.maxPer1000Words,
            },
          };
          // Reject unserializable items without discarding valid siblings.
          JSON.stringify(captured);
          findings.push(captured);
        } catch (error) {
          failures.push(String(error));
        }
      }
    } catch (error) {
      failures.push(String(error));
    }
    return { id, findings, failures };
  });
  const builtinRules = Object.fromEntries(
    entries
      .filter(([, rule]) => builtinRuleId(rule) !== undefined)
      .map(([id, rule]) => [id, builtinRuleOptions(rule)]),
  );
  return JSON.parse(
    native.finishRun(
      JSON.stringify({
        path: options.path,
        source: document.source,
        checks,
        builtin_rules: builtinRules,
        semantics: options.semantics,
        revision: options.revision,
      }),
      options.baseline,
      options.generateBaseline ?? false,
    ),
  ) as RunResult;
}

// Check one file's bytes the way the CLI does. `config` has the CLI's schema:
// its rules, overrides, severity policy, and extractors apply. `configDir`
// anchors override globs and extractor commands and resolves against the
// working directory. `path` is relative to `configDir` or absolute; `format`
// defaults to the one its extension implies, and a missing or unknown extension
// needs it. Extractors run as subprocesses, and the call blocks until they
// finish. An extractor that sets `command` runs only with
// `allowConfigCommands: true`; otherwise the rules that need it fail by name.
// Pass it only for a configuration you trust, because the command runs with
// this process's permissions.
export function checkFile(
  data: Uint8Array,
  options: {
    config: unknown;
    configDir: string;
    path: string;
    format?: string;
    baseline?: string;
    generateBaseline?: boolean;
    allowConfigCommands?: boolean;
  },
): RunResult {
  return JSON.parse(
    native.checkFile(
      data,
      JSON.stringify(options.config ?? {}),
      path.resolve(options.configDir),
      options.path,
      options.format,
      options.baseline,
      options.generateBaseline ?? false,
      options.allowConfigCommands ?? false,
    ),
  ) as RunResult;
}

export interface RunFragment {
  path: string | null;
  source: string;
  evidence: unknown;
  excerpt: string;
  context: string;
  context_occurrences: number;
  context_span: { start: number; end: number };
  // Half-open UTF-8 byte range in the run's source.
  span: { start: number; end: number };
  line: number;
  column: number;
}

/**
SDK checks have no CLI outcome. Read report.gate, report.completion and baseline_error.
*/
export interface RunResult {
  report: {
    version: number;
    completion: 'complete' | 'partial' | 'planned';
    gate: 'clean' | 'findings' | 'error' | 'not_evaluated';
    // Run provenance, such as image extraction details.
    details?: unknown;
    artifacts: {
      path: string;
      revision: unknown | null;
      comparison: unknown | null;
      // What each selected rule's judgments depend on, by rule ID.
      evaluation_identities: Record<string, string>;
      selected: string[];
      // Rules left out because they can't check this artifact; absent when none.
      skipped?: { rule: string; reason: string }[];
      // Text that prose rules didn't check because it may not be prose; absent when none.
      unread?: {
        span: { start: number; end: number };
        line: number;
        column: number;
        reason: string;
      }[];
      completed: string[];
      findings: {
        producer: { runner: 'sdk' | 'builtin' };
        rule_id: string;
        // Derivations that produced the finding's artifact; absent for a native view.
        derivations?: string[];
        message: string;
        accepted: boolean;
        severity: string;
        confidence: number | null;
        fragments: RunFragment[];
        frequency: {
          count: number;
          words: number;
          rate: number;
          per: number;
          maximum: number;
          exceeded: boolean;
        } | null;
      }[];
      snapshot: unknown | null;
      execution_errors: unknown[];
      failures: {
        extension: string;
        message: string;
        status: 'failed' | 'inconclusive';
        location?: {
          span: { start: number; end: number };
          line: number;
          column: number;
        };
        detail?: string;
        related?: unknown[];
      }[];
      outcomes: {
        rule: string;
        input: string;
        target: string;
        status: 'failed' | 'inconclusive';
        reason: string;
      }[];
      inputs: Record<string, unknown>;
    }[];
  };
  baseline: unknown | null;
  baseline_error: string | null;
}

/**
A service that the host supplies to a rule.
*/
export type RuleService =
  | 'decision-model'
  | 'web-search'
  | 'url-retrieval'
  | 'issue-states'
  | 'project-files'
  | 'document-review';

export interface RuleCatalogEntry {
  id: string;
  analysis: string;
  severity: string;
  asynchronous: boolean;
  /**
  Every host service the rule uses.
  */
  services: RuleService[];
  supports_confidence_threshold: boolean;
  /**
  Which file contents can change the result; `project` includes other files.
  */
  locality: 'occurrence' | 'document' | 'project';
  supports_comment_bodies: boolean;
  availability: { available: boolean; reason?: string };
  summary: string;
  rationale: string;
  fix: string;
  fix_safety: 'safe' | 'unsafe' | 'display' | null;
  semantics: string;
  options_schema: Record<string, unknown>;
}

export function listRules(): readonly RuleCatalogEntry[] {
  return JSON.parse(native.ruleCatalog()) as RuleCatalogEntry[];
}
