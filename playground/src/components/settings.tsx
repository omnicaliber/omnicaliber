import type { Playground } from '../use-playground';
import { LocalAIHelp } from './local-ai-status';
export function RemoteControls({ model }: { model: Playground }) {
  return (
    <div class="remote-settings">
      <p>
        Choose an AI provider in the Checks header. Automatic uses OpenRouter
        when a key is configured, otherwise Chrome’s local model when ready. An
        explicit choice never falls back to another provider.
      </p>
      <LocalAIHelp model={model} />
      <h3>OpenRouter</h3>
      <p class="hint">
        OpenRouter sends checked text to that service when it is the chosen
        provider. Your key stays in this page session. API charges apply.
      </p>
      <div class="remote-grid">
        <label>
          OpenRouter API key{' '}
          <input
            id="key"
            type="password"
            autoComplete="off"
            spellcheck={false}
            placeholder="Paste your key for this session"
            value={model.key}
            onInput={(event) => model.setKey(event.currentTarget.value)}
          />
        </label>
        <button type="button" id="clear-key" onClick={model.clearKey}>
          Clear key
        </button>
        <label>
          Model{' '}
          <input
            id="model"
            value={model.settings.model}
            onInput={(event) =>
              model.updateSettings({ model: event.currentTarget.value })
            }
          />
        </label>
        <label>
          Budget for this file (USD){' '}
          <input
            id="budget"
            type="number"
            min="0"
            step="0.001"
            value={model.settings.budget}
            onInput={(event) =>
              model.updateSettings({
                budget: Number(event.currentTarget.value),
              })
            }
          />
        </label>
        <label>
          Assumed USD / million input tokens{' '}
          <input
            id="price"
            type="number"
            min="0"
            step="0.001"
            value={model.settings.price}
            onInput={(event) =>
              model.updateSettings({ price: Number(event.currentTarget.value) })
            }
          />
        </label>
      </div>
      <p class="hint">
        Budget admission assumes 4 request bytes per input token and free
        output. The editable price is not a live quote. Estimates are admission
        limits, not guaranteed final charges. Provider-reported usage appears
        after a run.
      </p>
      <details>
        <summary>Usage and accounting</summary>
        <pre id="usage">
          {JSON.stringify(
            model.results[model.file.id]?.result?.accounting ?? {},
            null,
            2,
          )}
        </pre>
      </details>
    </div>
  );
}
