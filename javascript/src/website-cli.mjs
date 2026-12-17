#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import { writeFile } from 'node:fs/promises';
import path from 'node:path';
import { parseArgs } from 'node:util';
import { captureWebsite } from './website.mjs';

const help = `Usage: node javascript/src/website-cli.mjs URL --output NEW_DIRECTORY [options]
Capture a live page for omnicaliber. Requires Playwright's Chromium or Google Chrome.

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

try {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      help: { type: 'boolean' },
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
  } else {
    if (positionals.length !== 1 || !values.output) {
      throw new Error(help);
    }
    if (!values.lint && (values.rule || values.config)) {
      throw new Error('--rule and --config require --lint');
    }
    if (values.budget && !values.lint) {
      throw new Error('--budget requires --lint');
    }
    const output = path.resolve(values.output);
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
    const manifest = await captureWebsite({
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
    });
    process.stdout.write(`${path.join(output, 'manifest.json')}\n`);
    for (const error of manifest.errors) {
      process.stderr.write(`${error}\n`);
    }
    let status = manifest.complete ? 0 : 2;
    for (const provider of manifest.providers) {
      status = Math.max(
        status,
        { clean: 0, findings: 1, error: 2 }[provider.gate] ?? 2,
      );
      if (provider.report) {
        process.stdout.write(`${path.join(output, provider.report)}\n`);
      }
      for (const failure of provider.failures) {
        process.stderr.write(`${failure.extension}: ${failure.message}\n`);
      }
    }
    const nativeConfig = path.join(output, 'resolved-native-rules.json');
    if (values.lint) {
      await writeFile(nativeConfig, JSON.stringify(plan.native, null, 2), {
        flag: 'wx',
      });
    }
    if (values.lint && manifest.complete && plan.workers.length > 0) {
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
    if (values.lint && manifest.complete) {
      const inputs =
        contentRules.length > 0 ? [{ file: html, rules: contentRules }] : [];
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
                path.join(output, 'model-accounting.json'),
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
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 2;
}
