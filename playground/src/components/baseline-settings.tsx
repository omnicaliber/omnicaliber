import { useState } from 'preact/hooks';
import { download } from '../files';
import type { Playground } from '../use-playground';
export function BaselineSettings({ model }: { model: Playground }) {
  const [draft, setDraft] = useState(model.baseline);
  const [error, setError] = useState('');
  const entry = model.results[model.file.id];
  const result = entry?.result;
  const generatedBaseline = entry?.error ? undefined : result?.baseline;
  let status =
    result?.baseline_error ??
    (generatedBaseline
      ? 'Executed checks completed. You can accept or download their findings.'
      : 'Complete the selected checks to accept their findings.');
  if (generatedBaseline && entry?.skipped?.length) {
    status =
      'This baseline covers executed checks only. Unavailable AI checks were not run.';
  }
  if (model.baseline) {
    status =
      'Baseline applied to this file. Check the results for validation errors.';
  } else if (entry?.error) {
    status =
      'Some selected checks did not complete. Resolve the errors before accepting current findings.';
  }
  return (
    <details class="settings-section" id="baseline-settings">
      <summary>Accept existing findings</summary>
      <p>
        A baseline accepts findings for {model.file.name}. Accepted findings
        remain visible and do not fail the gate. Changes to the content or
        selected rules can make an entry stop matching.
      </p>
      <div class="toolbar">
        <button
          type="button"
          disabled={!generatedBaseline || !!model.baseline}
          onClick={() => model.applyBaseline(JSON.stringify(generatedBaseline))}
        >
          Accept current findings
        </button>
        <button
          type="button"
          disabled={!generatedBaseline && !model.baseline}
          onClick={() =>
            download(
              'baseline.json',
              model.baseline ? JSON.parse(model.baseline) : generatedBaseline,
            )
          }
        >
          Download baseline
        </button>
        <button
          type="button"
          disabled={!model.baseline}
          onClick={() => {
            model.applyBaseline('');
            setDraft('');
            setError('');
          }}
        >
          Clear baseline
        </button>
      </div>
      <p role="status">{status}</p>
      <form
        class="baseline-import"
        onSubmit={(event) => {
          event.preventDefault();
          try {
            JSON.parse(draft);
            if (new TextEncoder().encode(draft).length > 256 * 1024) {
              setError('The baseline exceeds 256 KiB. Use a smaller baseline.');
              return;
            }
            model.applyBaseline(draft);
            setError('');
          } catch {
            setError('Enter valid JSON. The previous baseline still applies.');
          }
        }}
      >
        <label>
          Import baseline JSON
          <textarea
            rows={4}
            value={draft}
            onInput={(event) => setDraft(event.currentTarget.value)}
            spellcheck={false}
          />
        </label>
        <button type="submit" disabled={!draft.trim()}>
          Apply baseline
        </button>
        <p role="alert">{error}</p>
      </form>
    </details>
  );
}
