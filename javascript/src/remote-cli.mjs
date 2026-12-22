import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { parseArgs } from 'node:util';
import {
  artifactPattern,
  captureRemote,
  githubIssues,
  isFetcher,
  readManifest,
  resource,
  verifyArtifact,
} from './remote.mjs';
import { runBatch } from './remote-batch.mjs';
import {
  conditionData,
  readPolicies,
  selectTargets,
} from './resource-policy.mjs';

const usage =
  'Usage: node javascript/src/remote-cli.mjs github|notion URL --output NEW_DIR [--lint EXECUTABLE --config FILE]\n       node javascript/src/remote-cli.mjs PLUGIN/FETCHER URL [--enumerate] --output NEW_DIR --lint EXECUTABLE --config FILE\n       node javascript/src/remote-cli.mjs replay DIR --lint EXECUTABLE --config FILE\n       node javascript/src/remote-cli.mjs github-issues OWNER/REPO --output NEW_DIR --lint EXECUTABLE --config FILE\n       node javascript/src/remote-cli.mjs replay-batch DIR --lint EXECUTABLE --config FILE\n       Add --resource-policy FILE to any lint invocation.';

function check(executable, config, inputs, environment, deadline) {
  const timeout = Math.min(120_000, deadline - Date.now());
  if (timeout <= 0) {
    process.stderr.write('Batch deadline reached\n');
    return 2;
  }
  const result = spawnSync(
    executable,
    [
      'check',
      '--no-env-file',
      '--no-cache',
      '--config',
      config,
      '--',
      ...inputs,
    ],
    { stdio: 'inherit', env: environment, timeout, killSignal: 'SIGTERM' },
  );
  if (result.error) {
    process.stderr.write(`${result.error.message}\n`);
  }
  return !result.error && [0, 1].includes(result.status) ? result.status : 2;
}

function readSource(values, id, target, deadline, shouldEnumerate = false) {
  const timeout = deadline === undefined ? undefined : deadline - Date.now();
  if (timeout <= 0) {
    throw new Error('Source deadline reached');
  }
  // The CLI handles SIGTERM by stopping its worker process groups.
  const result = spawnSync(
    values.lint,
    [
      'plugin',
      'read-source',
      ...(shouldEnumerate ? ['--enumerate'] : []),
      '--config',
      path.resolve(values.config),
      '--',
      id,
      target,
    ],
    {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
      timeout,
      killSignal: 'SIGTERM',
    },
  );
  if (result.error || !result.stdout || ![0, 2].includes(result.status)) {
    throw new Error(
      'Source command failed. Check the selected export with plugin read-source.',
    );
  }
  const data = JSON.parse(result.stdout);
  if (
    !Array.isArray(data.errors) ||
    (result.status === 0) !== (data.errors.length === 0)
  ) {
    throw new Error('Invalid result status');
  }
  return data;
}

function workerInventory(source, url, values) {
  const scope = { source, url: resource(source, url).requestedUrl };
  return {
    scope,
    async *discover(deadline) {
      const result = readSource(values, source, url, deadline, true);
      scope.description = result.scope;
      for (const error of result.errors) {
        yield { error };
      }
      for (const { id, url: target, revision, evidence } of result.items) {
        const item = { id, url: target, revision };
        if (evidence) {
          item.capture = (output) =>
            captureRemote({
              source,
              url: target,
              output,
              readSource: () => evidence,
            });
        }
        yield item;
      }
    },
    async retrieve(entry, output, deadline) {
      await captureRemote({
        source,
        url: entry.url,
        output,
        readSource: (id, target) => readSource(values, id, target, deadline),
      });
    },
  };
}

async function run() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      output: { type: 'string' },
      enumerate: { type: 'boolean' },
      lint: { type: 'string' },
      config: { type: 'string' },
      'resource-policy': { type: 'string' },
      help: { type: 'boolean' },
    },
  });
  if (values.help) {
    process.stdout.write(`${usage}\n`);
    return 0;
  }
  const [source, url] = positionals;
  const isBatch = source === 'github-issues' || source === 'replay-batch';
  const isReplay = source === 'replay' || source === 'replay-batch';
  if (
    positionals.length !== 2 ||
    (values.enumerate && !isFetcher(source)) ||
    ((isBatch ||
      isFetcher(source) ||
      values['resource-policy'] !== undefined) &&
      !values.lint) ||
    (isReplay ? values.output || !values.lint : !values.output) ||
    Boolean(values.lint) !== Boolean(values.config)
  ) {
    throw new Error(usage);
  }
  const policies =
    values['resource-policy'] === undefined
      ? []
      : await readPolicies(values['resource-policy']);
  const output = path.resolve(isReplay ? url : values.output);
  const { GITHUB_TOKEN, NOTION_TOKEN, GH_TOKEN, ...environment } = process.env;
  const evaluate = (manifest, directory, deadline) =>
    lintCapture(manifest, directory, values, policies, environment, deadline);
  if (values.enumerate) {
    return runBatch(output, workerInventory(source, url, values), evaluate);
  }
  if (isBatch) {
    return runBatch(
      output,
      isReplay ? undefined : githubIssues(url, GITHUB_TOKEN),
      evaluate,
    );
  }
  const manifest = isReplay
    ? await readManifest(output)
    : await captureRemote({
        source,
        url,
        output,
        token: source === 'github' ? GITHUB_TOKEN : NOTION_TOKEN,
        readSource: (id, target) => readSource(values, id, target),
      });
  return evaluate(manifest, output);
}

async function lintCapture(
  manifest,
  output,
  values,
  policies,
  environment,
  deadline = Infinity,
) {
  const custom = isFetcher(manifest.source);
  const valid = artifactPattern(manifest.source);
  if (!valid) {
    throw new Error('Unknown capture source');
  }
  process.stdout.write(
    `${manifest.requestedUrl} ${path.join(output, 'manifest.json')}\n`,
  );
  for (const error of manifest.errors) {
    process.stderr.write(`${error}\n`);
  }
  let status = manifest.complete && manifest.errors.length === 0 ? 0 : 2;
  const selected = policies.filter(
    (policy) => policy.source === manifest.source,
  );
  const conditions = new Set(selected.map((policy) => policy.when.artifact));
  const verified = new Map();
  const names = new Set();
  for (const artifact of manifest.artifacts) {
    try {
      if (!valid.test(artifact.path)) {
        throw new Error('Unexpected artifact');
      }
      const { file, bytes } = await verifyArtifact(output, artifact);
      if (custom) {
        const name = path.parse(artifact.path).name;
        if (names.has(name)) {
          throw new Error('Duplicate source artifact name');
        }
        names.add(name);
      }
      const input = { file };
      verified.set(artifact.path, input);
      if (conditions.has(artifact.path)) {
        input.data = conditionData(bytes);
      }
    } catch (error) {
      process.stderr.write(`${error.message}\n`);
      status = 2;
    }
  }
  const inputs = Array.from(verified.values(), (input) => input.file);
  if (
    (custom
      ? inputs.length === 0 || !manifest.id || !manifest.scope
      : inputs.every((file) => !file.endsWith('.json'))) ||
    (manifest.source === 'github' &&
      inputs.every((file) => !file.endsWith('.md')))
  ) {
    status = 2;
  }
  if (values.lint && inputs.length > 0) {
    status = Math.max(
      status,
      check(
        values.lint,
        path.resolve(values.config),
        inputs,
        environment,
        deadline,
      ),
    );
  }
  for (const policy of selected) {
    const { id, when, target, config } = policy;
    const label = `Policy ${id} (${when.artifact}#${when.pointer} -> ${target})`;
    try {
      const files = selectTargets(policy, verified, manifest);
      if (files.length === 0) {
        process.stdout.write(`${label} skipped (condition did not match)\n`);
        continue;
      }
      process.stdout.write(`${label} applied\n`);
      const result = check(values.lint, config, files, environment, deadline);
      if (result === 2) {
        process.stderr.write(`${label} incomplete: lint execution failed\n`);
      }
      status = Math.max(status, result);
    } catch (error) {
      process.stderr.write(`${label} incomplete: ${error.message}\n`);
      status = 2;
    }
  }
  return status;
}

try {
  process.exitCode = await run();
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 2;
}
