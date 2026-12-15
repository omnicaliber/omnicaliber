import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import {
  applicableFiles,
  browserChecks,
  optionsFor,
  requiresModel,
} from './checks';
import { createConfig, examples, initialSettings } from './config';
import { readFiles } from './files';
import { runInput } from './run-input';
import { loadExample } from './samples';
import type {
  CatalogRule,
  Concept,
  FileResult,
  Settings,
  SourceFile,
  SourceLocation,
  SourceRange,
} from './types';
import { useLocalAI } from './use-local-ai';
import { WorkerClient } from './worker-client';

const cancelled = 'Cancelled before this file completed.';

function decisionChecks(catalog: CatalogRule[]) {
  return catalog.filter((rule) => requiresModel(rule)).map((rule) => rule.id);
}

async function catalogRules(request: ReturnType<WorkerClient['request']>) {
  const response = await request;
  return 'catalog' in response ? response.catalog : [];
}

export function usePlayground() {
  const localAI = useLocalAI();
  const client = useMemo(() => new WorkerClient(), []);
  const [catalog, setCatalog] = useState<CatalogRule[]>([]);
  const [catalogError, setCatalogError] = useState('');
  const [files, setFiles] = useState<SourceFile[]>([
    {
      id: 0,
      name: 'markdown.md',
      kind: 'text',
      source: examples.markdown.source,
    },
  ]);
  const [selected, setSelected] = useState(0);
  const [example, setExample] = useState('markdown');
  const [settings, setSettings] = useState(initialSettings);
  const [results, setResults] = useState<Record<number, FileResult>>({});
  const [baselines, setBaselines] = useState<Record<number, string>>({});
  const [sourceNavigation, setSourceNavigation] = useState(0);
  const [finding, setFinding] = useState<SourceLocation>();
  const [concept, setConcept] = useState<Concept>();
  const [sourceSelection, setSourceSelection] = useState<SourceRange>();
  const [key, setKey] = useState('');
  const [provider, setProvider] = useState<
    'automatic' | 'local' | 'openrouter'
  >('automatic');
  const resolvedProvider =
    provider === 'automatic' ? (key.trim() ? 'openrouter' : 'local') : provider;
  const hasDecisionProvider =
    resolvedProvider === 'openrouter' ? Boolean(key.trim()) : localAI.ready;
  const [notices, setNotices] = useState('');
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState(
    'Ready. Run checks to inspect this example.',
  );
  const [validation, setValidation] = useState<Record<string, string>>({});
  const [validating, setValidating] = useState(true);
  const generation = useRef(0);
  const fileRead = useRef(0);
  const nextFile = useRef(1);
  const catalogRequest = useRef<Promise<CatalogRule[]>>(Promise.resolve([]));
  const controller = useRef<AbortController | undefined>(undefined);
  const file = files[selected];
  const requiresProvider = (id: string) =>
    catalog.some((rule) => rule.id === id && requiresModel(rule));
  useEffect(() => {
    let isCurrent = true;
    const request = client.request({ type: 'catalog' });
    catalogRequest.current = catalogRules(request);
    void request.then((response) => {
      if (!isCurrent) {
        return;
      }
      if ('catalog' in response) {
        setCatalog([...response.catalog, ...browserChecks]);
        setSettings((previous) => ({
          ...previous,
          enabled: [...previous.enabled, ...decisionChecks(response.catalog)],
        }));
      } else if ('error' in response) {
        setCatalogError(response.error);
      }
    });
    const clear = () => {
      setKey('');
      controller.current?.abort();
      client.cancel();
    };
    window.addEventListener('pagehide', clear);
    return () => {
      isCurrent = false;
      clear();
      client.dispose();
      window.removeEventListener('pagehide', clear);
    };
  }, [client]);
  useEffect(() => {
    let isCurrent = true;
    setValidating(true);
    const options = Object.fromEntries(
      catalog
        .filter(
          (rule) =>
            settings.enabled.includes(rule.id) &&
            applicableFiles(rule, files).length > 0 &&
            !rule.id.startsWith('browser/') &&
            (!requiresModel(rule) || hasDecisionProvider),
        )
        .map((rule) => [rule.id, optionsFor(rule, settings)]),
    );
    void client.request({ type: 'validate', options }).then((response) => {
      if (!isCurrent) {
        return;
      }
      setValidation(
        'validation' in response
          ? response.validation
          : {
              engine: 'Configuration could not be validated. Reload and retry.',
            },
      );
      setValidating(false);
    });
    return () => {
      isCurrent = false;
    };
  }, [catalog, settings, files, client, hasDecisionProvider]);
  const config = useMemo(() => {
    try {
      const enabled = catalog.filter(
        (rule) =>
          settings.enabled.includes(rule.id) &&
          !rule.id.startsWith('browser/') &&
          applicableFiles(rule, [file]).length > 0,
      );
      return createConfig(
        {
          ...settings,
          enabled: enabled.map((rule) => rule.id),
          options: Object.fromEntries(
            enabled.map((rule) => [rule.id, optionsFor(rule, settings)]),
          ),
        },
        catalog,
      );
    } catch {
      return;
    }
  }, [catalog, settings, file]);
  function clearSelection() {
    setFinding(undefined);
    setConcept(undefined);
    setSourceSelection(undefined);
  }
  function invalidate() {
    generation.current++;
    fileRead.current++;
    controller.current?.abort();
    controller.current = undefined;
    client.cancel();
    setBusy(false);
    setResults({});
    clearSelection();
    setProgress('Inputs or checks changed. Run checks for current results.');
  }
  function updateSettings(patch: Partial<Settings>) {
    invalidate();
    setValidating(true);
    setSettings((previous) => ({ ...previous, ...patch }));
  }
  function edit(source: string, isReference = false) {
    invalidate();
    setFiles((previous) =>
      previous.map((input) =>
        input.id === file.id
          ? { ...input, ...(isReference ? { reference: source } : { source }) }
          : input,
      ),
    );
  }
  async function reset(id = example || 'markdown') {
    invalidate();
    const ticket = ++fileRead.current;
    setBusy(true);
    setNotices('');
    try {
      // An example picked before the catalog arrives waits for it, so the
      // catalog's defaults can't replace the checks the example chose.
      const rules = await catalogRequest.current;
      const loaded = await loadExample(id, decisionChecks(rules));
      if (ticket !== fileRead.current) {
        return;
      }
      setFiles(
        loaded.files.map((input) => ({ ...input, id: nextFile.current++ })),
      );
      setSelected(0);
      setExample(id);
      setBaselines({});
      setSettings((previous) => ({
        ...loaded.settings,
        model: previous.model,
        budget: previous.budget,
        price: previous.price,
      }));
      setProgress('Example and recommended checks loaded. Ready to run.');
    } catch (error) {
      if (ticket === fileRead.current) {
        setNotices(String(error));
      }
    } finally {
      if (ticket === fileRead.current) {
        setBusy(false);
      }
    }
  }
  async function openFiles(incoming: FileList | File[]) {
    const ticket = ++fileRead.current;
    const loaded = await readFiles(incoming);
    if (ticket !== fileRead.current) {
      return;
    }
    if (loaded.files.length > 0) {
      invalidate();
      setBaselines({});
      setFiles(
        loaded.files.map((input) => ({ ...input, id: nextFile.current++ })),
      );
      setSelected(0);
      setExample('');
      setProgress('Files loaded. Your check settings were preserved.');
    }
    setNotices(loaded.errors.join('\n'));
  }
  const runnable = catalog.filter(
    (rule) =>
      settings.enabled.includes(rule.id) &&
      applicableFiles(rule, files).length > 0 &&
      (!requiresModel(rule) || hasDecisionProvider),
  );
  const usesDecisions = runnable.some((rule) => requiresModel(rule));
  const usesRemote =
    usesDecisions && resolvedProvider === 'openrouter' && Boolean(key.trim());
  const usesChrome =
    usesDecisions && resolvedProvider === 'local' && localAI.ready;
  const canRun =
    !busy &&
    !validating &&
    !catalogError &&
    runnable.length > 0 &&
    Object.keys(validation).length === 0;
  async function run() {
    if (!canRun) {
      return;
    }
    const epoch = ++generation.current;
    const abort = new AbortController();
    controller.current = abort;
    setBusy(true);
    setResults({});
    clearSelection();
    try {
      for (const input of files) {
        if (epoch !== generation.current || abort.signal.aborted) {
          break;
        }
        const skipped = catalog
          .filter(
            (rule) =>
              settings.enabled.includes(rule.id) &&
              requiresModel(rule) &&
              !hasDecisionProvider &&
              applicableFiles(rule, [input]).length > 0,
          )
          .map((rule) => rule.id);
        const executionSettings = {
          ...settings,
          enabled: settings.enabled.filter((id) => !skipped.includes(id)),
        };
        let result: FileResult;
        try {
          result = await runInput(
            input,
            executionSettings,
            catalog,
            resolvedProvider === 'openrouter' ? key : '',
            usesChrome,
            baselines[input.id],
            files.filter((other) => other.id !== input.id),
            client,
            abort.signal,
            (value) => {
              if (epoch === generation.current) {
                setProgress(value);
              }
            },
          );
        } catch (error) {
          result = {
            id: 0,
            error: error instanceof Error ? error.message : String(error),
          };
        }
        if (abort.signal.aborted && !result.result) {
          result = { id: 0, media: result.media, notRun: cancelled };
        }
        result.skipped = skipped;
        if (epoch === generation.current) {
          setResults((previous) => ({ ...previous, [input.id]: result }));
        }
      }
      if (epoch === generation.current) {
        if (abort.signal.aborted) {
          setProgress(
            'Cancelled. Completed results are retained; remaining files were not checked.',
          );
          setResults((previous) =>
            Object.fromEntries(
              files.map((input) => [
                input.id,
                previous[input.id] ?? {
                  id: 0,
                  notRun: cancelled,
                },
              ]),
            ),
          );
        } else {
          setProgress(
            'Run finished. Review findings and coverage for each file.',
          );
        }
      }
    } finally {
      if (epoch === generation.current) {
        setBusy(false);
        controller.current = undefined;
      }
    }
  }
  function cancel() {
    if (controller.current) {
      controller.current.abort();
      client.cancel();
      setProgress('Cancelling; retaining completed findings…');
    } else {
      invalidate();
      setProgress('Example loading cancelled. Previous input is retained.');
    }
  }

  return {
    catalog,
    catalogError,
    requiresProvider,
    files,
    file,
    selected,
    select: (index: number) => {
      setSelected(index);
      clearSelection();
    },
    example,
    reset,
    edit,
    openFiles,
    settings,
    updateSettings,
    results,
    config,
    finding,
    sourceNavigation,
    selectFinding: (value: SourceLocation) => {
      setSourceNavigation((value) => value + 1);
      setFinding(value);
      setConcept(undefined);
      setSourceSelection(undefined);
    },
    concept,
    selectConcept: (value: Concept) => {
      setSourceNavigation((value) => value + 1);
      setConcept(value);
      setFinding(undefined);
      setSourceSelection(undefined);
    },
    sourceSelection,
    selectSource: setSourceSelection,
    notices,
    key,
    setKey: (value: string) => {
      invalidate();
      setKey(value);
    },
    clearKey: () => {
      invalidate();
      setKey('');
    },
    busy,
    cancel,
    run,
    canRun,
    usesRemote,
    usesChrome,
    hasDecisionProvider,
    provider,
    setProvider: (value: typeof provider) => {
      invalidate();
      setProvider(value);
    },
    resolvedProvider,
    localAI,
    progress,
    validation,
    validating,
    baseline: baselines[file.id] ?? '',
    applyBaseline: (value: string) => {
      invalidate();
      setBaselines((previous) => ({ ...previous, [file.id]: value }));
    },
    usage: JSON.stringify(results[file.id]?.result?.accounting ?? {}, null, 2),
  };
}
export type Playground = ReturnType<typeof usePlayground>;
