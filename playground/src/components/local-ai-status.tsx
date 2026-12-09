import type { Playground } from '../use-playground';

const trial = 'https://chromestatus.com/feature/5155080092385280';

export function AIProviderStates({
  model,
  onConfigure,
}: {
  model: Playground;
  onConfigure: () => void;
}) {
  const isConfigured = Boolean(model.key.trim());
  const ai = model.localAI;
  const states = {
    checking: 'Checking…',
    available: 'Ready',
    downloadable: 'Download needed',
    downloading: 'Downloading…',
    unavailable: 'Unavailable',
    error: 'Check failed',
  };
  return (
    <div class="ai-provider-states">
      <label class="provider-choice">
        AI provider
        <select
          aria-label="AI provider"
          value={model.provider}
          disabled={model.busy}
          onChange={(event) =>
            model.setProvider(
              event.currentTarget.value as typeof model.provider,
            )
          }
        >
          <option value="automatic">Automatic</option>
          <option value="local">Local AI</option>
          <option value="openrouter">OpenRouter</option>
        </select>
      </label>
      <button type="button" aria-haspopup="dialog" onClick={onConfigure}>
        Local AI: {ai.preparing ? 'Setting up…' : states[ai.status]}
        {model.resolvedProvider === 'local' && ai.ready && (
          <span class="provider-selected"> · In use</span>
        )}
      </button>
      <button type="button" aria-haspopup="dialog" onClick={onConfigure}>
        OpenRouter: {isConfigured ? 'Configured' : 'Not configured'}
        {model.resolvedProvider === 'openrouter' && isConfigured && (
          <span class="provider-selected"> · In use</span>
        )}
      </button>
    </div>
  );
}

export function LocalAIStatus({ model }: { model: Playground }) {
  const ai = model.localAI;
  const titles = {
    checking: 'Checking local AI…',
    available: 'Local AI ready',
    downloadable: 'Local AI needs a model download',
    downloading: 'Chrome is downloading the AI model',
    unavailable: 'Local AI unavailable',
    error: 'Could not check local AI',
  };
  const descriptions = {
    checking: '',
    available: 'Selected AI checks can run in Chrome without an API key.',
    downloadable:
      'Chrome is enabled. Download its model to run AI checks on this device.',
    downloading: 'Check its status when the download finishes.',
    unavailable: 'Use OpenRouter, or enable Chrome’s Decisions API.',
    error: 'Try again, or use OpenRouter in AI settings.',
  };
  return (
    <div class="local-ai-status">
      <div class="local-ai-copy">
        <strong role="status">
          {ai.preparing ? 'Setting up local AI…' : titles[ai.status]}
        </strong>
        <p class="hint">
          {ai.preparing ? ai.message : descriptions[ai.status]}
        </p>
        {model.resolvedProvider === 'openrouter' && model.key.trim() && (
          <p class="hint">AI checks currently use your OpenRouter key.</p>
        )}
        {ai.status === 'error' && ai.message && (
          <p role="alert">{ai.message}</p>
        )}
      </div>
      <div class="local-ai-action">
        {ai.preparing && (
          <button type="button" onClick={ai.cancel}>
            Cancel setup
          </button>
        )}
        {!ai.preparing && ai.status === 'downloadable' && (
          <button
            type="button"
            disabled={model.busy}
            onClick={() => void ai.prepare()}
          >
            Download AI model
          </button>
        )}
        {!ai.preparing && ['downloading', 'error'].includes(ai.status) && (
          <button
            type="button"
            disabled={model.busy}
            onClick={() => void ai.refresh()}
          >
            Check status
          </button>
        )}
        {!ai.preparing && ai.status === 'unavailable' && (
          <a href={trial} target="_blank" rel="noreferrer">
            Enable local AI
          </a>
        )}
      </div>
    </div>
  );
}

export function LocalAIHelp({ model }: { model: Playground }) {
  const ai = model.localAI;
  return (
    <>
      <LocalAIStatus model={model} />
      {ai.status === 'unavailable' && (
        <p class="hint">
          In a Chrome build supporting the developer trial, open{' '}
          <code>chrome://flags/#decisions-api</code>, enable Decisions API, and
          restart. Availability also depends on your browser settings and
          hardware.
        </p>
      )}
    </>
  );
}
