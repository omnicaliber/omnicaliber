#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { readManifest, verifyArtifact } from './remote.mjs';
import { redactUrls } from './remote-batch.mjs';
import { auditSitemap } from './sitemap.mjs';
import { captureWebsite } from './website.mjs';

const help = `Usage: node javascript/src/website-cli.mjs URL --output NEW_DIRECTORY [options]
Capture a live page for omnicaliber. Requires Playwright's Chromium or Google Chrome.

  --sitemap URL               Audit listed pages instead of a positional URL (requires --output, --lint and --config)
  --replay-batch DIR          Recheck a sitemap batch with --lint and --config
  --replay DIR                Instead of URL and --output, lint saved evidence with --lint and --config
  --mode rendered|static       Default: rendered; static disables JavaScript
  --channel chromium|chrome   Default: bundled Chromium; chrome uses installed Chrome
  --ready-selector CSS        Wait for a visible element after the load event
  --width N --height N        Viewport CSS pixels (default 1280 x 720)
  --timeout N                 Capture timeout in milliseconds (default 30000)
  --lint EXECUTABLE           Rust CLI executable for shared rule resolution and captured artifacts
  --rule ID                   Qualified rule ID, repeatable; requires --lint and --config
  --budget FILE               Model assumptions and per-invocation spending cap; requires --lint
  --config FILE               OmniCaliber configuration with plugins, rules, and overrides; requires --lint

Exit codes: 0 capture/lint succeeded, 1 lint findings, 2 incomplete capture or error.
Provider findings are saved in providers/PROVIDER/report.json.
Without --lint, saves artifacts only. No crawl or screenshot comparison is performed.
`;

let temporary;
try {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      help: { type: 'boolean' },
      sitemap: { type: 'string' },
      'replay-batch': { type: 'string' },
      replay: { type: 'string' },
      output: { type: 'string' },
      mode: { type: 'string' },
      channel: { type: 'string' },
      'ready-selector': { type: 'string' },
      width: { type: 'string' },
      height: { type: 'string' },
      timeout: { type: 'string' },
      lint: { type: 'string' },
      budget: { type: 'string' },
      rule: { type: 'string', multiple: true },
      config: { type: 'string' },
    },
  });
  if (values.help) {
    process.stdout.write(help);
  } else if ('sitemap' in values || 'replay-batch' in values) {
    if (
      positionals.length > 0 ||
      values.replay !== undefined ||
      ('replay-batch' in values
        ? !values['replay-batch'] ||
          Object.keys(values).some(
            (key) =>
              !['replay-batch', 'lint', 'config', 'budget', 'rule'].includes(
                key,
              ),
          )
        : !values.output || !values.sitemap)
    ) {
      throw new Error(help);
    }
    process.exitCode = await auditSitemap(values);
  } else {
    if (
      values.replay
        ? positionals.length ||
          !values.lint ||
          Object.keys(values).some(
            (key) =>
              !['replay', 'config', 'lint', 'rule', 'budget'].includes(key),
          )
        : positionals.length !== 1 || !values.output
    ) {
      throw new Error(help);
    }
    if (!values.lint && (values.rule || values.config)) {
      throw new Error('--rule and --config require --lint');
    }
    if (values.budget && !values.lint) {
      throw new Error('--budget requires --lint');
    }
    const output = path.resolve(values.replay ?? values.output);
    const saved = values.replay ? await readManifest(output) : undefined;
    if (saved && !['static', 'rendered'].includes(saved.mode)) {
      throw new Error('Expected a website capture');
    }
    if (saved) {
      values.mode = saved.mode;
    }
    const html = values.mode === 'static' ? 'source.html' : 'rendered.html';
    let plan = {
      providers: [],
      native: { rules: {} },
      analyses: {},
      workers: [],
    };
    if (values.lint) {
      if (!values.config) {
        throw new Error('--lint requires --config');
      }
      const described = spawnSync(
        values.lint,
        [
          'plugin',
          'browser-plan',
          '--config',
          path.resolve(values.config),
          ...(values.rule ?? []).flatMap((rule) => ['--rule', rule]),
          '--',
          path.join(output, html),
        ],
        { encoding: 'utf8', shell: false },
      );
      if (described.error || described.status !== 0) {
        throw new Error(
          described.error?.message ??
            described.stderr ??
            'Cannot resolve selected rules',
        );
      }
      plan = JSON.parse(described.stdout);
    }
    const contextualRules = Object.keys(plan.analyses).filter(
      (id) => plan.analyses[id] === 'image-alt',
    );
    const imageAnalyses = new Set(['svg', 'svg-pixels', 'image-pixels']);
    const imageRules = Object.keys(plan.analyses).filter((id) =>
      imageAnalyses.has(plan.analyses[id]),
    );
    const contentRules = Object.keys(plan.analyses).filter(
      (id) =>
        plan.analyses[id] !== 'image-alt' &&
        !imageAnalyses.has(plan.analyses[id]),
    );
    const manifest =
      saved ??
      (await captureWebsite({
        url: positionals[0],
        output,
        mode: values.mode,
        channel: values.channel,
        readySelector: values['ready-selector'],
        providers: plan.providers,
        analyses: contextualRules.length > 0 ? ['image-alt'] : [],
        ...(values.width && { width: Number(values.width) }),
        ...(values.height && { height: Number(values.height) }),
        ...(values.timeout && { timeout: Number(values.timeout) }),
      }));
    process.stdout.write(`${path.join(output, 'manifest.json')}\n`);
    const sourceUrl = new URL(manifest.requestedUrl);
    process.stdout.write(`${sourceUrl.origin}${sourceUrl.pathname}\n`);
    for (const error of manifest.errors) {
      process.stderr.write(`${redactUrls(error)}\n`);
    }
    let status = manifest.complete && manifest.errors.length === 0 ? 0 : 2;
    if (saved) {
      for (const provider of plan.providers) {
        process.stderr.write(
          Object.keys(provider.rules).join(', ') +
            ': requires a live browser session\n',
        );
        status = 2;
      }
      if (contextualRules.length > 0 && !manifest.imageAlt) {
        process.stderr.write(
          contextualRules.join(', ') +
            ': needs image contexts captured in a live browser session\n',
        );
        status = 2;
        contextualRules.length = 0;
      }
      temporary = await mkdtemp(path.join(os.tmpdir(), 'omnicaliber-replay-'));
    }
    const reports = saved ? [] : manifest.providers;
    for (const provider of reports) {
      status = Math.max(
        status,
        { clean: 0, findings: 1, error: 2 }[provider.gate] ?? 2,
      );
      if (provider.report) {
        process.stdout.write(`${path.join(output, provider.report)}\n`);
      }
      for (const failure of provider.failures) {
        process.stderr.write(
          `${failure.extension}: ${redactUrls(failure.message)}\n`,
        );
      }
    }
    const nativeConfig = path.join(
      temporary ?? output,
      'resolved-native-rules.json',
    );
    if (values.lint) {
      await writeFile(nativeConfig, JSON.stringify(plan.native, null, 2), {
        flag: 'wx',
      });
    }
    async function available(file) {
      if (!saved) {
        return manifest.complete;
      }
      try {
        const artifact = manifest.artifacts.find((item) => item.path === file);
        if (!artifact) {
          throw new Error(`Missing artifact: ${file}`);
        }
        await verifyArtifact(output, artifact);
        return true;
      } catch (error) {
        process.stderr.write(`${redactUrls(error.message)}\n`);
        status = 2;
        return false;
      }
    }
    const canCheckHtml = Boolean(
      values.lint &&
        (plan.workers.length > 0 || contentRules.length > 0) &&
        (await available(html)),
    );
    if (canCheckHtml && plan.workers.length > 0) {
      const result = spawnSync(
        values.lint,
        [
          'check',
          '--config',
          path.resolve(values.config),
          ...(values.budget ? ['--budget', path.resolve(values.budget)] : []),
          ...plan.workers.flatMap((rule) => ['--rule', rule]),
          '--',
          path.join(output, html),
        ],
        { stdio: 'inherit', shell: false },
      );
      status = Math.max(
        status,
        [0, 1, 2].includes(result.status) ? result.status : 2,
      );
    }
    if (values.lint && (saved || manifest.complete)) {
      const inputs =
        canCheckHtml && contentRules.length > 0
          ? [{ file: html, rules: contentRules }]
          : [];
      for (const rule of imageRules) {
        const artifacts = manifest.artifacts.filter(
          (artifact) =>
            ['referenced-image', 'screenshot'].includes(artifact.kind) &&
            (plan.analyses[rule] === 'image-pixels'
              ? /\.(png|jpg)$/.test(artifact.path)
              : artifact.path.endsWith('.svg')),
        );
        if (artifacts.length === 0) {
          process.stderr.write(
            `${rule}: no captured image supplies the required analysis\n`,
          );
          status = 2;
        }
        inputs.push(
          ...artifacts.map((artifact) => ({
            file: artifact.path,
            rules: [rule],
          })),
        );
      }
      for (const input of inputs) {
        if (input.file !== html && !(await available(input.file))) {
          continue;
        }
        const arguments_ = [
          'check',
          '--config',
          nativeConfig,
          ...(values.budget ? ['--budget', path.resolve(values.budget)] : []),
          ...input.rules.flatMap((rule) => ['--rule', rule]),
          '--',
          path.join(output, input.file),
        ];
        const result = spawnSync(values.lint, arguments_, {
          stdio: 'inherit',
          shell: false,
        });
        if (result.error) {
          process.stderr.write(`${result.error.message}\n`);
        }
        status = Math.max(
          status,
          [0, 1, 2].includes(result.status) ? result.status : 2,
        );
      }
    }
    if (contextualRules.length > 0) {
      const accounting =
        saved && values.budget
          ? await mkdtemp(path.join(output, 'replay-'))
          : output;
      if (accounting !== output) {
        process.stdout.write(
          `${path.join(accounting, 'model-accounting.json')}\n`,
        );
      }
      const result = spawnSync(
        values.lint,
        [
          'check',
          '--format',
          'website',
          '--config',
          nativeConfig,
          ...(values.budget
            ? [
                '--budget',
                path.resolve(values.budget),
                '--accounting-report',
                path.join(accounting, 'model-accounting.json'),
              ]
            : []),
          ...contextualRules.flatMap((rule) => ['--rule', rule]),
          '--',
          path.join(output, 'image-alt-contexts.json'),
        ],
        { stdio: 'inherit', shell: false },
      );
      if (result.error) {
        process.stderr.write(`${result.error.message}\n`);
      }
      status = Math.max(
        status,
        [0, 1, 2].includes(result.status) ? result.status : 2,
      );
    }
    process.exitCode = status;
  }
} catch (error) {
  process.stderr.write(`${redactUrls(error.message)}\n`);
  process.exitCode = 2;
} finally {
  if (temporary) {
    await rm(temporary, { recursive: true, force: true });
  }
}
