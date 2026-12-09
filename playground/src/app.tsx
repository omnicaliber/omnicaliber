import { render } from 'preact';
import { BaselineSettings } from './components/baseline-settings';
import { CapabilityWalkthrough } from './components/capability-explorer';
import { ChecksPanel } from './components/checks-panel';
import { DocumentPanel } from './components/document-panel';
import { InspectionPanel } from './components/inspection-panel';
import { MediaPanel } from './components/media-panel';
import { ExportSettings } from './components/settings';
import { samples } from './samples';
import { documentation, sourceRepository } from './showcase';
import type { FileResult } from './types';
import { usePlayground } from './use-playground';
import '../style.css';

function App() {
  const model = usePlayground();
  const entry = model.results[model.file.id];
  const kind = model.file.kind;
  let execution = 'Runs on this device · no OpenRouter requests';
  if (model.usesRemote) {
    execution = `Uses OpenRouter · budget $${model.settings.budget} per applicable file`;
  } else if (model.usesChrome) {
    execution = 'Uses Chrome Decisions API · on device · no API charges';
  }
  return (
    <>
      <header>
        <a class="wordmark" href={documentation}>
          OmniCaliber<span> / playground</span>
        </a>
        <nav class="header-links" aria-label="Project">
          <a href={documentation}>Documentation</a>
          <a class="github-link" href={sourceRepository}>
            <span class="sr-only">GitHub</span>
            <svg viewBox="0 0 16 16" width="22" height="22" aria-hidden="true">
              <path
                fill="currentColor"
                d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"
              />
            </svg>
          </a>
        </nav>
      </header>
      <main>
        <section class="intro">
          <h1>Check your content</h1>
          <p>
            Choose an example or upload files. Select checks, run them, and
            inspect the evidence.
          </p>
        </section>
        <section
          class="input-toolbar"
          aria-label="Choose content"
          onDragOver={(event) => event.preventDefault()}
          onDrop={(event) => {
            event.preventDefault();
            if (event.dataTransfer && !model.busy) {
              void model.openFiles(event.dataTransfer.files);
            }
          }}
        >
          <label>
            Example
            <select
              id="examples"
              aria-label="Example"
              value={model.example}
              disabled={model.busy}
              onChange={(event) => void model.reset(event.currentTarget.value)}
            >
              <option value="" disabled>
                Uploaded files
              </option>
              {Object.entries(samples).map(([id, label]) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <span class="input-or">or</span>
          <label class="button upload-button">
            Upload files
            <input
              id="files"
              type="file"
              multiple
              disabled={model.busy}
              accept=".txt,.md,.markdown,.json,.jsonl,.yaml,.yml,.csv,.pdf,.docx,.png,.jpg,.jpeg,.wav,.mp3,.ogg,.m4a,.webm,.flac,.aac"
              onChange={(event) => {
                if (event.currentTarget.files) {
                  void model.openFiles(event.currentTarget.files);
                }
                event.currentTarget.value = '';
              }}
            />
          </label>
          <p class="hint">
            Drop files here. Up to 10 files: text and records ≤256 KiB each;
            documents, images, and audio ≤10 MiB each.
          </p>
        </section>
        <div id="notices" role="alert">
          {model.catalogError || model.notices}
        </div>
        <ChecksPanel model={model} />
        <div class="run-toolbar">
          <button
            id="run-checks"
            type="button"
            class="primary"
            disabled={!model.canRun}
            onClick={() => void model.run()}
          >
            {model.busy ? 'Running…' : 'Run checks'}
          </button>
          {model.busy && (
            <button type="button" onClick={model.cancel}>
              Cancel
            </button>
          )}
          <div>
            <p>{execution}</p>
            <p class="hint" role="status">
              {model.validating
                ? 'Validating check configuration…'
                : model.progress}
            </p>
          </div>
        </div>
        {(kind === 'audio' ||
          kind === 'relationships' ||
          model.settings.enabled.includes('browser/chart-type')) && (
          <p class="model-note">
            Experimental local models download from Hugging Face on first run.
            Input stays on this device. Audio is limited to 30 seconds of
            English speech; passage scores are not factual verification.
          </p>
        )}
        {model.files.length > 1 && (
          <nav class="file-queue" aria-label="Loaded files">
            {model.files.map((file, index) => (
              <button
                type="button"
                key={file.id}
                aria-pressed={model.selected === index}
                onClick={() => model.select(index)}
              >
                {file.name}
                <small>{fileStatus(model.results[file.id])}</small>
              </button>
            ))}
          </nav>
        )}
        <div class="workspace-heading">
          <div>
            <h2>{model.file.name}</h2>
            <p class="hint">
              {kind === 'documents'
                ? 'Document review · extracted text checks'
                : 'File review'}
            </p>
          </div>
        </div>
        <div class="workspace">
          {kind === 'text' ? (
            <DocumentPanel model={model} />
          ) : (
            <MediaPanel key={model.file.id} model={model} />
          )}
          <InspectionPanel key={model.file.id} model={model} />
        </div>
        <div class="advanced-details">
          <BaselineSettings key={model.file.id} model={model} />
          <details class="settings-section" id="exports">
            <summary>Export findings and configuration</summary>
            <ExportSettings model={model} />
          </details>
          {kind !== 'text' && (
            <details class="native-examples">
              <summary>Native workflow reference</summary>
              <CapabilityWalkthrough selected={kind} />
            </details>
          )}
        </div>
        <footer>
          <span id="version">
            Rust {entry?.result?.engine_version ?? ''} · {__REVISION__} · Wasm
          </span>
          <p>
            Local checks run in your browser. OpenRouter checks send eligible
            text only when enabled and run. Without a key, ready Chrome
            Decisions API models run enabled AI checks on device. Keys stay in
            this session.
          </p>
          <a href={`${documentation}reference/integrations/`}>
            Use OmniCaliber in your workflow
          </a>
        </footer>
      </main>
    </>
  );
}
const root = document.querySelector('#app');
if (root) {
  render(<App />, root);
}

function fileStatus(entry?: FileResult) {
  if (!entry) {
    return 'Not run';
  }
  if (
    entry.error ||
    entry.result?.errors.length ||
    entry.result?.coverage.some((check) => check.status !== 'completed')
  ) {
    return 'Incomplete';
  }
  if (entry.result) {
    const count = entry.result.findings.length;
    return count
      ? `${count} ${count === 1 ? 'finding' : 'findings'}`
      : 'No findings';
  }
  return entry.media?.scores ? 'Assessment ready' : 'Incomplete';
}
