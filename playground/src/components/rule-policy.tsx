import { useState } from 'preact/hooks';
import type { Playground } from '../use-playground';
export function RulePolicy({
  model,
  id,
  severity,
  confidence,
}: {
  model: Playground;
  id: string;
  severity: string;
  confidence: boolean;
}) {
  const [error, setError] = useState('');
  const policy = model.settings.policies[id] ?? {};
  const update = (patch: typeof policy) =>
    model.updateSettings({
      policies: { ...model.settings.policies, [id]: { ...policy, ...patch } },
    });
  return (
    <details class="rule-policy">
      <summary>Finding policy</summary>
      <div class="policy-fields">
        <label>
          Severity
          <select
            aria-label={`Severity for ${id}`}
            value={policy.severity ?? ''}
            onChange={(event) =>
              update({
                severity: (event.currentTarget.value ||
                  undefined) as typeof policy.severity,
              })
            }
          >
            <option value="">Rule default ({severity})</option>
            <option value="error">Error</option>
            <option value="warning">Warning</option>
            <option value="info">Info</option>
          </select>
        </label>
        {confidence && (
          <label>
            Minimum confidence
            <input
              aria-label={`Minimum confidence for ${id}`}
              type="number"
              min="0"
              max="1"
              step="0.01"
              placeholder="Rule default"
              value={policy.confidence_threshold ?? ''}
              onInput={(event) => {
                const input = event.currentTarget;
                if (input.validity.valid) {
                  setError('');
                  update({
                    confidence_threshold:
                      input.value === '' ? undefined : input.valueAsNumber,
                  });
                } else {
                  setError(
                    'Enter a confidence between 0 and 1. The previous threshold still applies.',
                  );
                }
              }}
            />
          </label>
        )}
      </div>
      <p role="alert">{error}</p>
      {confidence && (
        <p>
          Findings below the threshold remain visible and do not fail the gate.
          Checks without a confidence score are unaffected.
        </p>
      )}
    </details>
  );
}
