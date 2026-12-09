import { createRequire } from 'node:module';
import type { Document } from './document.ts';
import { builtinRuleId, builtinRuleOptions, type Rule } from './rules.ts';

const require = createRequire(import.meta.url);
const native = require('../native.node') as {
  ruleCatalog(): string;
  finishRun(
    request: string,
    baseline: string | undefined,
    generate: boolean,
  ): string;
};

// Evaluate callbacks once; Rust owns evidence, baseline matching, and the gate.
export function run(
  document: Document,
  rules: Readonly<Record<string, Rule>>,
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
  const checks = entries.map(([id, rule]) => {
    const findings = [];
    const failures: string[] = [];
    try {
      for (const finding of rule.check(document)) {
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
            check_id: finding.checkId,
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

export interface RunResult {
  report: {
    version: number;
    completion: 'complete' | 'partial' | 'planned';
    gate: 'clean' | 'findings' | 'error' | 'not_evaluated';
    artifacts: {
      path: string;
      revision: unknown | null;
      comparison: unknown | null;
      semantics: string;
      selected: string[];
      completed: string[];
      findings: {
        producer: { runner: 'sdk' };
        rule_id: string;
        message: string;
        accepted: boolean;
        severity: string;
        confidence: number | null;
        fragments: unknown[];
        frequency: {
          count: number;
          words: number;
          rate: number;
          per: number;
          maximum: number;
          exceeded: boolean;
        } | null;
      }[];
      failures: { extension: string; message: string }[];
      inputs: Record<string, unknown>;
    }[];
  };
  baseline: unknown | null;
  baseline_error: string | null;
}

export interface RuleCatalogEntry {
  id: string;
  analysis: string;
  severity: string;
  asynchronous: boolean;
  requires_async_service: boolean;
  requires_decision_model: boolean;
  supports_confidence_threshold: boolean;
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
