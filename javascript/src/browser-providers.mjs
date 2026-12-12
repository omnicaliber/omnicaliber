import { pathToFileURL } from 'node:url';

async function bounded(operation, timeout) {
  let timer;
  try {
    return await Promise.race([
      Promise.try(operation),
      new Promise((_, reject) => {
        timer = setTimeout(
          () => reject(new Error(`Provider exceeded ${timeout} ms`)),
          timeout,
        );
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

const namespace = (id) =>
  `providers/${encodeURIComponent(id).replaceAll('.', '%2E')}`;

function failureReport(manifest, selection, failures) {
  return {
    version: 4,
    completion: 'partial',
    gate: 'error',
    artifacts: [
      {
        path: manifest.requestedUrl,
        revision: null,
        evaluation_identities: Object.fromEntries(
          Object.keys(selection.rules).map((rule) => [
            rule,
            `${selection.id}@${selection.version}`,
          ]),
        ),
        comparison: null,
        snapshot: null,
        selected: Object.keys(selection.rules),
        completed: [],
        inputs: {},
        findings: [],
        failures,
        outcomes: [],
      },
    ],
  };
}

// A severity in the configuration replaces the one the provider chose.
function applySeverities(report, severities = {}) {
  const findings = report.artifacts.flatMap((artifact) => artifact.findings);
  for (const finding of findings) {
    if (Object.hasOwn(severities, finding.rule_id)) {
      finding.severity = severities[finding.rule_id];
    }
  }
}

function validateReport(report, rules) {
  if (
    report?.version !== 4 ||
    !Array.isArray(report.artifacts) ||
    !['clean', 'findings', 'error'].includes(report.gate) ||
    !['complete', 'partial'].includes(report.completion)
  ) {
    throw new Error('Provider must return RunReport v4');
  }
  const selected = new Set();
  for (const artifact of report.artifacts) {
    for (const key of [
      'selected',
      'completed',
      'findings',
      'failures',
      'outcomes',
    ]) {
      if (!Array.isArray(artifact[key])) {
        throw new TypeError(`Missing report array: ${key}`);
      }
    }
    for (const id of artifact.selected) {
      if (!Object.hasOwn(rules, id)) {
        throw new Error(`Unselected provider rule: ${id}`);
      }
      selected.add(id);
    }
    const invalid = [];
    const retain = (key, valid) => {
      artifact[key] = artifact[key].filter((entry) => {
        if (valid(entry)) {
          return true;
        }
        invalid.push({
          extension: 'browser/provider',
          message: `Malformed provider ${key} entry`,
        });
        return false;
      });
    };
    retain(
      'findings',
      (finding) =>
        finding &&
        Object.hasOwn(rules, finding.rule_id) &&
        ['info', 'warning', 'error'].includes(finding.severity) &&
        typeof finding.accepted === 'boolean',
    );
    retain(
      'outcomes',
      (outcome) =>
        outcome &&
        ['failed', 'inconclusive'].includes(outcome.status) &&
        ['rule', 'input', 'target', 'reason'].every(
          (key) => typeof outcome[key] === 'string',
        ),
    );
    retain(
      'failures',
      (failure) =>
        failure &&
        typeof failure.extension === 'string' &&
        typeof failure.message === 'string',
    );
    retain(
      'completed',
      (id) => typeof id === 'string' && Object.hasOwn(rules, id),
    );
    artifact.failures.push(...invalid);
  }
  if (selected.size !== Object.keys(rules).length) {
    throw new Error('Provider omitted selected rule coverage');
  }
}

export class BrowserProviders {
  static async load(selections, timeout = 30_000) {
    const providers = [];
    const identities = new Set();
    for (const selection of selections) {
      if (
        !/^[a-zA-Z0-9_.-]+$/.test(selection.id) ||
        identities.has(selection.id) ||
        Object.keys(selection.rules).length === 0
      ) {
        throw new Error(
          'Providers require unique identities and selected rules',
        );
      }
      identities.add(selection.id);
      const module = await bounded(
        () => import(pathToFileURL(selection.module).href),
        timeout,
      );
      const provider = await bounded(
        () => module.createProvider({ rules: selection.rules }),
        timeout,
      );
      if (
        typeof provider.analyze !== 'function' ||
        typeof provider.finish !== 'function'
      ) {
        throw new TypeError(
          `${selection.id}: expected analyze and finish provider hooks`,
        );
      }
      providers.push({ selection, provider, failures: [], ready: false });
    }
    return new BrowserProviders(providers, timeout);
  }

  constructor(providers, timeout) {
    this.timeout = timeout;
    this.providers = providers;
  }

  async prepare(page) {
    for (const record of this.providers) {
      try {
        await bounded(() => record.provider.prepare?.({ page }), this.timeout);
        record.ready = true;
      } catch (error) {
        record.failures.push({
          extension: record.selection.id,
          message: error.message,
        });
      }
    }
  }

  async analyze(context) {
    for (const record of this.providers) {
      if (!record.ready) {
        continue;
      }
      let isActive = true;
      try {
        const save = this.saver(record, context.save);
        await bounded(
          () =>
            record.provider.analyze({
              ...context,
              save: (...arguments_) => {
                return isActive
                  ? save(...arguments_)
                  : Promise.reject(new Error('Provider analysis has ended'));
              },
            }),
          this.timeout,
        );
      } catch (error) {
        record.failures.push({
          extension: record.selection.id,
          message: error.message,
        });
      } finally {
        isActive = false;
      }
    }
  }

  saver(record, save) {
    return (file, bytes, kind) => {
      if (file === '.' || file === '..' || !/^[a-zA-Z0-9_.-]+$/.test(file)) {
        throw new Error('Provider artifact names must be plain filenames');
      }
      return save(`${namespace(record.selection.id)}/raw/${file}`, bytes, kind);
    };
  }

  async finish(manifest, save) {
    const summaries = [];
    for (const record of this.providers) {
      const { selection, failures } = record;
      let result;
      try {
        result = await bounded(
          () => record.provider.finish({ manifest }),
          this.timeout,
        );
        validateReport(result.report, selection.rules);
        applySeverities(result.report, selection.severities);
      } catch (error) {
        failures.push({ extension: selection.id, message: error.message });
        result = { report: failureReport(manifest, selection, []) };
      }
      if (!record.ready && failures.length === 0) {
        failures.push({
          extension: selection.id,
          message: 'Live-page analysis did not start',
        });
      }
      const completed = new Set(
        result.report.artifacts.flatMap((artifact) => artifact.completed),
      );
      for (const id of Object.keys(selection.rules)) {
        if (!completed.has(id)) {
          failures.push({
            extension: id,
            message: 'Selected rule did not complete',
          });
        }
      }
      if (!manifest.complete) {
        failures.push(
          ...manifest.errors.map((message) => ({
            extension: 'website/capture',
            message,
          })),
        );
      }
      if (failures.length > 0) {
        result.report.artifacts.push(
          failureReport(manifest, selection, failures).artifacts[0],
        );
      }
      const incomplete =
        failures.length > 0 ||
        !manifest.complete ||
        result.report.completion === 'partial' ||
        result.report.artifacts.some(
          (artifact) =>
            artifact.failures.length > 0 || artifact.outcomes.length > 0,
        );
      result.report.completion = incomplete ? 'partial' : 'complete';
      const hasFindings = result.report.artifacts.some((artifact) =>
        artifact.findings.some(
          (finding) => finding.severity === 'error' && !finding.accepted,
        ),
      );
      result.report.gate = hasFindings ? 'findings' : 'clean';
      if (incomplete) {
        result.report.gate = 'error';
      }
      let reportPath = null;
      try {
        const artifact = await save(
          `${namespace(selection.id)}/report.json`,
          `${JSON.stringify(result.report, null, 2)}\n`,
          'provider-report',
        );
        reportPath = artifact.path;
      } catch (error) {
        failures.push({
          extension: selection.id,
          message: `Cannot retain provider report: ${error.message}`,
        });
        result.report.gate = 'error';
      }
      summaries.push({
        id: selection.id,
        version: selection.version,
        rules: selection.rules,
        report: reportPath,
        failures,
        gate: result.report.gate,
        details: result.details,
      });
    }
    return summaries;
  }
}
