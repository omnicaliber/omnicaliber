import axe from 'axe-core';

const qualify = (id) => `axe-core/${id}`;
const severities = new Map([
  ['critical', 'error'],
  ['serious', 'error'],
  ['moderate', 'warning'],
  ['minor', 'info'],
]);
const severity = (impact) => severities.get(impact) ?? 'error';

function accessibilityRequest(rules, exclude = []) {
  if (
    !Array.isArray(rules) ||
    rules.length === 0 ||
    rules.some((id) => typeof id !== 'string' || id.length === 0)
  ) {
    throw new Error('accessibilityRules must be a nonempty array of rule IDs');
  }
  if (
    !Array.isArray(exclude) ||
    exclude.some((value) => typeof value !== 'string' || !value)
  ) {
    throw new Error('accessibilityExclude must contain nonempty CSS selectors');
  }
  return {
    analyzer: { name: 'axe-core', version: axe.version },
    selected: [...new Set(rules)],
    configuration: { iframes: false, exclude },
    scope: {
      included: 'main document and open shadow roots; rule-specific visibility',
      excluded: [
        'child-frame contents',
        'closed shadow roots',
        'unvisited application states',
      ],
      screenshot: 'sequential viewport overview; no defect pixel association',
    },
    execution: 'not_started',
    reviewComplete: false,
    evidenceComplete: false,
    results: [],
    failures: [],
  };
}

// Install before saved observations, without inserting a script element into the DOM.
async function prepareAccessibility(page) {
  await page.evaluate(axe.source);
  await page.evaluate(() => {
    const roots = new Set();
    const state = { mutations: 0, changes: [], roots, observer: undefined };
    const visit = (root) => {
      if (roots.has(root)) {
        return;
      }
      roots.add(root);
      state.observer.observe(root, {
        subtree: true,
        childList: true,
        attributes: true,
        characterData: true,
      });
      for (const element of root.querySelectorAll('*')) {
        if (element.shadowRoot) {
          visit(element.shadowRoot);
        }
      }
    };
    state.observer = new globalThis.MutationObserver((records) => {
      state.mutations += records.length;
      state.changes.push(
        ...records
          .slice(0, Math.max(0, 20 - state.changes.length))
          .map((record) => ({
            type: record.type,
            target: record.target.nodeName,
            attribute: record.attributeName,
          })),
      );

      for (const root of roots) {
        for (const element of root.querySelectorAll('*')) {
          if (element.shadowRoot) {
            visit(element.shadowRoot);
          }
        }
      }
    });
    visit(globalThis.document);
    Object.defineProperty(globalThis, '__omnicaliberObservation', {
      value: state,
      configurable: true,
    });
  });
}

async function associate(page, result, renderedHtml, snapshotElements) {
  const nodes = [...result.violations, ...result.incomplete].flatMap(
    (rule) => rule.nodes,
  );
  return page.evaluate(
    ({ nodes, renderedHtml, snapshotElements }) => {
      const saved = new globalThis.DOMParser().parseFromString(
        renderedHtml,
        'text/html',
      );
      const elements = [...saved.querySelectorAll('*')];
      const isSameInventory =
        elements.length === snapshotElements.length &&
        elements.every(
          (element, index) =>
            element.localName === snapshotElements[index].tag &&
            JSON.stringify(
              Object.fromEntries(
                [...element.attributes].map((attribute) => [
                  attribute.name,
                  attribute.value,
                ]),
              ),
            ) === JSON.stringify(snapshotElements[index].attributes),
        );
      return nodes.map((node) => {
        const unavailable = (reason) => ({
          target: node.target,
          dom: 'unavailable',
          reason,
          screenshot: 'overview_only',
        });
        if (!isSameInventory) {
          return unavailable('serialized DOM and element inventory differ');
        }
        if (node.target.length !== 1 || typeof node.target[0] !== 'string') {
          return unavailable(
            'frame or shadow selector outside saved light DOM',
          );
        }
        try {
          const selector = node.target[0];
          const previous = saved.querySelectorAll(selector);
          const current = globalThis.document.querySelectorAll(selector);
          if (previous.length !== 1 || current.length !== 1) {
            return unavailable(
              'selector does not uniquely identify saved and live light DOM',
            );
          }
          if (
            previous[0].outerHTML !== current[0].outerHTML ||
            current[0].outerHTML !== node.html
          ) {
            return unavailable(
              'saved, live, and analyzer HTML differ or analyzer HTML is truncated',
            );
          }
          return {
            target: node.target,
            dom: 'matching_observation',
            elementIndex: elements.indexOf(previous[0]),
            screenshot: 'overview_only',
          };
        } catch {
          return unavailable('selector cannot be resolved in saved light DOM');
        }
      });
    },
    { nodes, renderedHtml, snapshotElements },
  );
}

async function scanAccessibility(page, scan, renderedHtml, elements, save) {
  scan.startedAt = new Date().toISOString();
  scan.documentUrl = page.url();
  scan.framesExcluded = page
    .frames()
    .filter((frame) => frame !== page.mainFrame())
    .map((frame) => frame.url());
  scan.execution = 'running';
  const known = new Set(axe.getRules().map((rule) => rule.ruleId));
  for (const [index, rule] of scan.selected.entries()) {
    try {
      if (!known.has(rule)) {
        throw new Error(`Unknown axe rule: ${rule}`);
      }
      const result = await page.evaluate(
        async ({ rule, exclude }) =>
          globalThis.axe.run(
            { exclude },
            {
              runOnly: { type: 'rule', values: [rule] },
              iframes: false,
              resultTypes: [
                'violations',
                'incomplete',
                'passes',
                'inapplicable',
              ],
            },
          ),
        { rule, exclude: scan.configuration.rules[rule]?.exclude ?? [] },
      );
      // Retain the engine's exact result before attempting optional DOM association.
      const bytes = JSON.stringify(result);
      const artifact = await save(
        `accessibility-${index}.json`,
        bytes,
        'accessibility-raw',
      );
      const record = { rule, artifact, result, bytes, associations: [] };
      scan.results.push(record);
      try {
        record.associations = await associate(
          page,
          result,
          renderedHtml,
          elements.elements,
        );
      } catch (error) {
        record.associationError = error.message;
      }
    } catch (error) {
      scan.failures.push({ extension: qualify(rule), message: error.message });
    }
  }
  try {
    scan.observation = await page.evaluate(() => {
      const state = globalThis.__omnicaliberObservation;
      if (!state) {
        return {
          available: false,
          reason: 'document changed or observer unavailable',
        };
      }
      state.mutations += state.observer.takeRecords().length;
      state.observer.disconnect();
      return {
        available: true,
        mutations: state.mutations,
        changes: state.changes,
        observedRoots: state.roots.size,
      };
    });
  } catch (error) {
    scan.observation = { available: false, reason: error.message };
  }
  scan.finishedAt = new Date().toISOString();
  scan.finalDocumentUrl = page.url();
  scan.execution = scan.failures.length > 0 ? 'partial' : 'complete';
  scan.reviewComplete =
    scan.failures.length === 0 &&
    scan.results.every(({ result }) => result.incomplete.length === 0) &&
    scan.observation.available &&
    scan.observation.mutations === 0 &&
    scan.documentUrl === scan.finalDocumentUrl;
  scan.evidenceComplete =
    scan.reviewComplete &&
    scan.results.every(
      (record) =>
        !record.associationError &&
        record.associations.every(
          (association) => association.dom === 'matching_observation',
        ),
    );
}

function diagnostic(record, violation, node, start) {
  const excerpt = JSON.stringify(node);
  const span = {
    start: Buffer.byteLength(record.bytes.slice(0, start)),
    end:
      Buffer.byteLength(record.bytes.slice(0, start)) +
      Buffer.byteLength(excerpt),
  };
  const identity = {
    digest: record.artifact.sha256,
    byte_length: record.artifact.bytes,
  };
  return {
    rule_id: qualify(violation.id),
    finding_code: violation.id,
    severity: severity(node.impact ?? violation.impact),
    confidence: null,
    accepted: false,
    related: [],
    frequency: null,
    message: `${violation.help}: ${node.failureSummary ?? violation.description} (${violation.helpUrl})`,
    fragments: [
      {
        path: record.artifact.path,
        source: 'analyzer',
        evidence: {
          representation: {
            original: identity,
            analysis: identity,
            kind: 'Source',
            provider: 'source mapping',
          },
          span,
          precision: 'Exact',
          locations: [{ Text: span }],
        },
        excerpt,
        context: excerpt,
        context_occurrences: 0,
        context_span: { start: 0, end: Buffer.byteLength(excerpt) },
        span,
        line: 1,
        column: span.start + 1,
      },
    ],
  };
}

// RunReport v4 coordinates address retained analyzer JSON, never application source.
function accessibilityReport(manifest) {
  const scan = manifest.accessibility;
  const findings = [];
  const outcomes = [];
  for (const record of scan.results) {
    for (const violation of record.result.violations) {
      let cursor = record.bytes.indexOf(JSON.stringify(violation));
      for (const node of violation.nodes) {
        const start = record.bytes.indexOf(JSON.stringify(node), cursor);
        if (start === -1) {
          throw new Error('Analyzer evidence missing from retained result');
        }
        findings.push(diagnostic(record, violation, node, start));
        cursor = start + JSON.stringify(node).length;
      }
    }
    for (const incomplete of record.result.incomplete) {
      outcomes.push({
        rule: qualify(incomplete.id),
        input: 'page',
        target: JSON.stringify(incomplete.nodes.map((node) => node.target)),
        status: 'inconclusive',
        reason: `${incomplete.help}; review ${record.artifact.path}`,
      });
    }
  }
  if (
    !scan.observation?.available ||
    scan.observation.mutations > 0 ||
    scan.documentUrl !== scan.finalDocumentUrl
  ) {
    outcomes.push({
      rule: 'axe-core/observation',
      input: 'page',
      target: manifest.requestedUrl,
      status: 'inconclusive',
      reason:
        'Page state changed during observations or could not be observed; saved evidence is sequential',
    });
  }
  const failures = [
    ...scan.failures,
    ...manifest.errors.map((message) => ({
      extension: 'website/capture',
      message,
    })),
  ];
  if (scan.execution === 'not_started') {
    failures.push({
      extension: 'axe-core/scan',
      message: 'Accessibility scan did not start',
    });
  }
  const hasErrors = failures.length > 0 || outcomes.length > 0;
  const findingGate = findings.some((finding) => finding.severity === 'error')
    ? 'findings'
    : 'clean';
  return {
    version: 4,
    completion: hasErrors ? 'partial' : 'complete',
    gate: hasErrors ? 'error' : findingGate,
    artifacts: [
      {
        path: manifest.documentUrl ?? manifest.requestedUrl,
        revision: null,
        evaluation_identities: Object.fromEntries(
          scan.selected.map((rule) => [
            qualify(rule),
            `axe-core@${scan.analyzer.version}:${JSON.stringify(scan.configuration)}`,
          ]),
        ),
        comparison: null,
        snapshot: null,
        selected: scan.selected.map((rule) => qualify(rule)),
        completed: scan.results.map((record) => qualify(record.rule)),
        inputs: Object.fromEntries(
          scan.selected.map((rule) => [
            qualify(rule),
            {
              page: {
                source: 'page',
                path: manifest.documentUrl ?? manifest.requestedUrl,
                snapshot: null,
                error: null,
                evaluation: {
                  capture: {
                    requestedUrl: manifest.requestedUrl,
                    startedAt: manifest.startedAt,
                    artifacts: manifest.artifacts.filter(
                      (artifact) => artifact.kind !== 'accessibility-report',
                    ),
                  },
                  browser: manifest.browser,
                  readiness: manifest.readiness,
                  analyzer: scan.analyzer,
                  scope: scan.scope,
                  configuration: scan.configuration,
                  startedAt: scan.startedAt,
                  finishedAt: scan.finishedAt,
                  documentUrl: scan.documentUrl,
                  observation: scan.observation,
                  framesExcluded: scan.framesExcluded,
                  execution: scan.execution,
                  reviewComplete: scan.reviewComplete,
                  evidenceComplete: scan.evidenceComplete,
                  coverage: scan.results
                    .filter((record) => record.rule === rule)
                    .map((record) => ({
                      raw: record.artifact.path,
                      passes: record.result.passes.map((item) => ({
                        id: item.id,
                        nodes: item.nodes.length,
                      })),
                      inapplicable: record.result.inapplicable.map(
                        (item) => item.id,
                      ),
                      associations: record.associations,
                      associationError: record.associationError,
                    })),
                  baselines: 'unsupported',
                  suppressions: 'unsupported',
                  conformance: 'not assessed',
                },
              },
            },
          ]),
        ),
        findings,
        failures,
        outcomes,
      },
    ],
  };
}

function accessibilitySummary(scan) {
  return {
    ...scan,
    results: scan.results.map(
      ({ bytes: _bytes, result: _result, ...record }) => record,
    ),
  };
}

// Called once for the selected exports, within the host's existing browser session.
export function createProvider({ rules }) {
  const selected = Object.keys(rules).map((id) => id.slice('axe-core/'.length));
  const scan = accessibilityRequest(selected);
  scan.configuration = {
    iframes: false,
    rules: Object.fromEntries(
      Object.entries(rules).map(([id, options]) => [
        id.slice('axe-core/'.length),
        options,
      ]),
    ),
  };
  return {
    async prepare({ page }) {
      await prepareAccessibility(page);
    },
    async analyze({ page, renderedHtml, elements, save }) {
      await scanAccessibility(page, scan, renderedHtml, elements, save);
    },
    finish({ manifest }) {
      return {
        report: accessibilityReport({ ...manifest, accessibility: scan }),
        details: accessibilitySummary(scan),
      };
    },
  };
}
