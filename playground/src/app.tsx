import { render } from 'preact';
import { CapabilityWalkthrough } from './components/capability-explorer';
import { ChecksPanel } from './components/checks-panel';
import { DocumentPanel } from './components/document-panel';
import { InspectionPanel } from './components/inspection-panel';
import { MediaPanel } from './components/media-panel';
import { statusText } from './results';
import { exampleWalkthroughs, experiments, samples } from './samples';
import { documentation, githubUrl } from './showcase';
import { usePlayground } from './use-playground';
import '../style.css';

function App() {
  const model = usePlayground();
  if (!model.file) {
    return model.notices ? (
      <main>
        <p role="alert">{model.notices}</p>
        <button
          type="button"
          disabled={model.busy}
          onClick={() => void model.reset('markdown')}
        >
          Open the Markdown example
        </button>
      </main>
    ) : (
      <main>
        <p role="status">Loading example…</p>
      </main>
    );
  }
  const experiment = experiments.find(({ id }) => id === model.example);
  const hint =
    model.example === 'clean'
      ? 'Run checks on the clean draft. Add {{customer_name}} and run again to catch the placeholder.'
      : (experiment?.hint ??
        'Run checks, then select a finding to see the evidence.');
  let progress = model.progress;
  if (model.validating) {
    progress = 'Validating check configuration…';
  } else if (
    !model.canRun &&
    !model.busy &&
    !model.catalogError &&
    Object.keys(model.validation).length === 0
  ) {
    progress =
      'No selected check can run on these files. Open “Choose and configure checks” to enable an applicable check.';
  }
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
          <a class="github-link" href={githubUrl}>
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
          <h1>What can you check?</h1>
          <section class="experiments" aria-label="Quick examples">
            {experiments.map(({ id, title }) => (
              <button
                type="button"
                key={id}
                aria-pressed={model.example === id}
                disabled={model.busy}
                onClick={() => void model.reset(id)}
              >
                {title}
              </button>
            ))}
          </section>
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
              aria-describedby="upload-limits"
              type="file"
              multiple
              disabled={model.busy}
              accept=".txt,.md,.markdown,.mdx,.rs,.js,.jsx,.mjs,.cjs,.ts,.mts,.cts,.tsx,.py,.pyi,.toml,.json,.jsonl,.yaml,.yml,.csv,.pdf,.docx,.png,.jpg,.jpeg,.wav,.mp3,.ogg,.m4a,.webm,.flac,.aac"
              onChange={(event) => {
                if (event.currentTarget.files) {
                  void model.openFiles(event.currentTarget.files);
                }
                event.currentTarget.value = '';
              }}
            />
          </label>
          <p id="upload-limits" class="hint">
            Drop up to 10 files here. Text and records up to 256 KiB each, other
            files up to 10 MiB each.
          </p>
          {model.example && (
            <p class="hint" aria-live="polite">
              {hint}
            </p>
          )}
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
              {progress}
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
        {model.example === 'sync-blocks' && model.usesChrome && (
          <p class="model-note">
            This example’s AI check was calibrated with OpenRouter. Chrome’s
            on-device model may not be able to decide it.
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
                <small>{statusText(model.results[file.id])}</small>
              </button>
            ))}
          </nav>
        )}
        <div class="workspace-heading">
          <h2>{model.file.name}</h2>
          <p class="hint">
            {model.file.viewHint ??
              (kind === 'documents'
                ? 'Document review · extracted text checks'
                : 'File review')}
          </p>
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
          <details class="native-examples">
            <summary>Native workflow reference</summary>
            <CapabilityWalkthrough
              key={`${model.example}:${kind}`}
              selected={exampleWalkthroughs[model.example] ?? kind}
            />
          </details>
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
