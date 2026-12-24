import { applicability, optionsFor, requiresModel } from './checks';
import { assumptions, createConfig, defaultsOff } from './config';
import {
  audioSamples,
  extractDocument,
  imagePixels,
  recognize,
} from './live/extract';
import { execute } from './live/runtime';
import type { Extraction } from './live/types';
import type {
  CatalogRule,
  FileResult,
  MediaResult,
  Settings,
  SourceFile,
} from './types';
import type { WorkerClient } from './worker-client';

export async function runInput(
  input: SourceFile,
  settings: Settings,
  catalog: CatalogRule[],
  key: string,
  shouldUseChrome: boolean,
  baseline: string | undefined,
  others: SourceFile[],
  client: WorkerClient,
  signal: AbortSignal,
  progress: (value: string) => void,
): Promise<FileResult> {
  const selected = catalog.filter(
    (rule) => settings.enabled.includes(rule.id) && !applicability(rule, input),
  );
  if (selected.length === 0) {
    return {
      id: 0,
      notRun:
        'No enabled checks apply to this file. Enable a check in the Checks panel.',
    };
  }
  const native = selected.filter((rule) => !rule.id.startsWith('browser/'));
  const config = createConfig(
    {
      ...settings,
      enabled: native.map((rule) => rule.id),
      options: Object.fromEntries(
        native.map((rule) => [rule.id, optionsFor(rule, settings)]),
      ),
    },
    catalog,
  );
  const references = native.some((rule) =>
    rule.services.includes('project-files'),
  );
  const files =
    references || native.some((rule) => rule.analysis === 'linked-source')
      ? linkedFiles(input, others)
      : undefined;
  const options = {
    path: input.name,
    extracted_text: ['images', 'audio', 'documents'].includes(input.kind),
    baseline: baseline || undefined,
    generate_baseline: !baseline,
    project: references
      ? {
          ...input.project,
          // Each load gives the immutable blob a fresh queue ID.
          binary_files: Object.fromEntries(
            others
              .filter((other) => other.blob && !other.project?.duplicate)
              .map((other) => [other.name, String(other.id)]),
          ),
        }
      : undefined,
    files,
    checked_peers: Object.keys(files ?? {}),
  };
  const errors: string[] = [];
  let source = input.source;
  let media: MediaResult | undefined;
  if (input.kind !== 'text') {
    const bytes = input.blob
      ? await input.blob.arrayBuffer()
      : new TextEncoder().encode(
          input.kind === 'records'
            ? source
            : JSON.stringify({ source, reference: input.reference }),
        ).buffer;
    const snapshot = Array.from(
      new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)),
      (value) => value.toString(16).padStart(2, '0'),
    ).join('');
    media = { text: source, snapshot, notes: [] };
    if (input.kind === 'relationships') {
      if (!source.trim() || !input.reference?.trim()) {
        throw new Error('Both passages are required.');
      }
      if (source.length + input.reference.length > 2000) {
        throw new Error(
          'Keep the two passages under 2,000 characters in total.',
        );
      }
      const result = await execute(
        { task: 'compare', statement: source, reference: input.reference },
        signal,
        progress,
      );
      return { id: 0, media: { ...media, ...result } };
    }
    if (input.kind !== 'records') {
      if (!input.blob) {
        throw new Error('Choose a file first.');
      }
      if (selected.some((rule) => rule.id === 'browser/chart-type')) {
        try {
          const result = await execute(
            { task: 'chart', ...(await imagePixels(input.blob)) },
            signal,
            progress,
          );
          media = { ...media, scores: result.scores, model: result.model };
        } catch (error) {
          signal.throwIfAborted();
          errors.push(
            `Chart classification incomplete: ${error instanceof Error ? error.message : String(error)}`,
          );
        }
      }
      if (native.length > 0) {
        let extraction: Extraction | undefined;
        try {
          if (input.kind === 'audio') {
            const result = await execute(
              {
                task: 'audio',
                samples: await audioSamples(input.blob, signal),
              },
              signal,
              progress,
            );
            extraction = result.extraction;
            media.model = result.model;
          } else {
            extraction =
              input.kind === 'images'
                ? await recognize(input.blob, signal, progress)
                : await extractDocument(input.blob, signal, progress);
          }
        } catch (error) {
          return {
            id: 0,
            media,
            error: [
              ...errors,
              `Text extraction incomplete: ${error instanceof Error ? error.message : String(error)}`,
            ].join('\n'),
          };
        }
        if (!extraction) {
          throw new Error(
            'No extracted text was returned. No prose checks were completed.',
          );
        }
        source = extraction.text;
        errors.push(...(extraction.failures ?? []));
        media = {
          ...media,
          text: source,
          extraction,
          notes: extraction.omissions,
        };
        if (!source.trim()) {
          return {
            id: 0,
            media,
            error: [
              ...errors,
              'No text was extracted. Prose checks could not be completed.',
            ].join('\n'),
          };
        }
      }
    }
  }
  signal.throwIfAborted();
  if (native.length === 0) {
    return { id: 0, media, error: errors.join('\n') || undefined };
  }
  progress(`Checking ${input.name}…`);
  if (shouldUseChrome && native.some((rule) => requiresModel(rule))) {
    const paths = [input.name, ...Object.keys(options.files ?? {})];
    if (paths.some((path) => /\.mdx$/i.test(path))) {
      // runChrome uses an engine on the page's own thread, where a parser crash
      // can't be recovered. Parse the file in the worker first. The sync rule
      // also parses the files that it links.
      const parsed = await client.request({
        type: 'local',
        source,
        config: {
          ...config,
          rules: {
            ...defaultsOff(catalog),
            'omnicaliber/no-em-dash': {},
            'omnicaliber/sync': {},
          },
        },
        options: { path: input.name, files: options.files },
      });
      if ('error' in parsed) {
        // Rules that don't need the parsed file, such as the line limit, can
        // still report. The others, including AI checks, are listed as failed.
        const local = await client.request({
          type: 'local',
          source,
          config,
          options,
        });
        if (!('result' in local)) {
          return { id: 0, media, error: parsed.error };
        }
        return {
          ...local,
          media,
          error: local.result.errors.includes(parsed.error)
            ? undefined
            : parsed.error,
        };
      }
    }
    const { runChrome } = await import('./chrome-run');
    const response = await runChrome(source, config, options, signal);
    return {
      ...response,
      media,
      error:
        [...errors, response.error].filter(Boolean).join('\n') || undefined,
    };
  }
  const remote = !!key.trim() && native.some((rule) => requiresModel(rule));
  const tasks = { text: 'local', records: 'records' } as const;
  const task =
    input.kind === 'text' || input.kind === 'records'
      ? tasks[input.kind]
      : 'extracted';
  const response = await client.request(
    remote
      ? {
          type: 'remote',
          source,
          config,
          options,
          key: key.trim(),
          assumptions: assumptions(settings),
        }
      : {
          type: task,
          source,
          config,
          options,
          format: input.format,
        },
  );
  if ('result' in response || 'error' in response) {
    return {
      ...response,
      media,
      error:
        [...errors, ...('error' in response ? [response.error] : [])].join(
          '\n',
        ) || undefined,
    };
  }
  throw new Error('The engine returned an unexpected response.');
}

function linkedFiles(
  input: SourceFile,
  others: SourceFile[],
): Record<string, string> {
  const texts = others.filter((other) =>
    ['text', 'records'].includes(other.kind),
  );
  return Object.fromEntries(
    texts
      .filter((other) => other.name !== input.name && !other.project?.duplicate)
      .map((other) => [other.name, other.source]),
  );
}
