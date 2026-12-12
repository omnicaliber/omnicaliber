import { useEffect, useState } from 'preact/hooks';
import { outcome } from '../results';
import type { Playground } from '../use-playground';
import { SettingsDrawer } from './settings-drawer';

export function OverlayPanel({ model }: { model: Playground }) {
  const [drawer, setDrawer] = useState<string>();
  const [kind, setKind] = useState('');
  const [status, setStatus] = useState('');
  const entry = model.results[model.file.id];
  const captures = entry?.result?.overlay.captures ?? [];
  // Undetermined checks appear in Results; they don't affect extraction.
  const errors = [
    ...new Set([
      ...outcome(entry).failed.map((item) => item.message),
      ...captures.flatMap((capture) => capture.errors),
    ]),
  ];
  const concepts = captures.flatMap((capture) => capture.concepts);
  const selected = model.concept;
  const inspected = concepts.find((concept) => concept.id === drawer);
  useEffect(() => {
    setDrawer(undefined);
    setKind('');
    setStatus('');
  }, [model.file.id]);
  useEffect(() => setDrawer(undefined), [entry]);
  const selection = model.sourceSelection;
  const filtered = concepts.filter(
    (concept) =>
      (!kind || concept.kind === kind) &&
      (!status || concept.status === status) &&
      (!selection ||
        concept.utf16.some((span) =>
          selection.start === selection.end
            ? span.start <= selection.start && selection.start < span.end
            : span.start < selection.end && selection.start < span.end,
        )),
  );
  let extractionStatus = 'Not run';
  if (errors.length > 0) {
    extractionStatus = 'Analysis incomplete';
  } else if (captures.length > 0) {
    extractionStatus = `${filtered.length} of ${concepts.length} items`;
  } else if (entry) {
    extractionStatus = 'Text analysis not run';
  }
  return (
    <section
      class="results-panel overlay-panel"
      aria-labelledby="overlay-heading"
    >
      <div class="panel-heading">
        <h2 id="overlay-heading">Semantic overlay</h2>
        <span role="status" id="overlay-status">
          {extractionStatus}
        </span>
      </div>
      <div class="overlay-controls">
        {!!entry?.skipped?.length && (
          <p class="hint">
            AI checks were not run because the selected provider was
            unavailable. Extracted claims remain unverified.
          </p>
        )}
        {errors.length > 0 && <p role="alert">{errors.join('\n')}</p>}
        {captures
          .filter((capture) => capture.extraction !== 'present')
          .map((capture, index) => (
            <p key={index} class="hint">
              {capture.scope}: {capture.extraction}
            </p>
          ))}
        {entry?.media && (
          <p class="hint">
            Claims come from extracted text. OCR and transcription can omit or
            misread content; visual meaning and tone of voice are not analyzed.
          </p>
        )}
        {entry?.media?.notes.map((note) => (
          <p key={note} class="hint">
            {note}
          </p>
        ))}
        <p class="hint overlay-intro">
          Select an item to highlight its source. Claims begin as unverified
          candidates.
        </p>
        {concepts.length > 0 && (
          <>
            <div class="overlay-filters">
              <label>
                Item type
                <select
                  aria-label="Item type"
                  value={kind}
                  onChange={(event) => setKind(event.currentTarget.value)}
                >
                  <option value="">All types</option>
                  {[...new Set(concepts.map((concept) => concept.kind))].map(
                    (type) => (
                      <option key={type} value={type}>
                        {typeLabel(type)}
                      </option>
                    ),
                  )}
                </select>
              </label>
              <label>
                Analysis status
                <select
                  aria-label="Analysis status"
                  value={status}
                  onChange={(event) => setStatus(event.currentTarget.value)}
                >
                  <option value="">All statuses</option>
                  {[...new Set(concepts.map((concept) => concept.status))].map(
                    (value) => (
                      <option key={value} value={value}>
                        {value === 'not_requested' || value === 'planned'
                          ? 'AI not run'
                          : value}
                      </option>
                    ),
                  )}
                </select>
              </label>
            </div>
            {selection && (
              <button
                type="button"
                onClick={() => model.selectSource(undefined)}
              >
                Clear source selection filter
              </button>
            )}
          </>
        )}
      </div>
      <div id="concepts">
        {filtered.map((concept) => (
          <div class="concept-row" key={concept.id}>
            <button
              type="button"
              class="concept"
              aria-pressed={selected?.id === concept.id}
              onClick={() => model.selectConcept(concept)}
            >
              {concept.label}
              <small>
                {typeLabel(concept.kind)} · {concept.origin}
                {concept.status !== 'parsed' &&
                  (concept.status === 'not_requested' ||
                  concept.status === 'planned'
                    ? ' · AI not run'
                    : ` · AI ${concept.status} · ${concept.verification.replaceAll('_', ' ')}`)}
              </small>
            </button>
            {(Object.keys(concept.properties).length > 0 || concept.error) && (
              <button
                type="button"
                class="concept-properties"
                aria-label={`View ${typeLabel(concept.kind)} properties`}
                onClick={() => {
                  model.selectConcept(concept);
                  setDrawer(concept.id);
                }}
              >
                Properties
              </button>
            )}
          </div>
        ))}
        {captures.length > 0 && filtered.length === 0 && (
          <p class="empty">
            {concepts.length === 0
              ? 'No overlay items yet. Run prose checks on text to explore its claims.'
              : 'No concepts match these filters.'}
          </p>
        )}
      </div>
      {captures.length > 0 && (
        <details class="overlay-extraction">
          <summary>Extraction details</summary>
          <p>
            Structure and claim candidates update when you run checks. AI
            properties require enabled AI checks and an available decision
            model.
          </p>
          {model.file.kind === 'text' && (
            <p>Select text in Edit source to filter items by location.</p>
          )}
          {captures.map((capture, index) => (
            <div key={index} class="capture-summary">
              <p>
                {capture.scope} · {capture.extraction}
              </p>
              {capture.suppressed_candidates > 0 && (
                <p>
                  {capture.suppressed_candidates} candidates excluded by
                  suppression comments.
                </p>
              )}
            </div>
          ))}
        </details>
      )}
      {inspected && (
        <SettingsDrawer
          title={`${typeLabel(inspected.kind)} properties`}
          closeLabel="Close properties"
          onClose={() => setDrawer(undefined)}
        >
          <div class="concept-detail" id="concept-detail">
            <p>
              {inspected.kind} · {inspected.label}
            </p>
            {inspected.error && <p role="alert">{inspected.error}</p>}
            <p class="hint">
              Produced by {inspected.origin}.{' '}
              {inspected.status === 'parsed'
                ? 'No AI evaluation needed.'
                : 'Model-derived values include their producer, model, and uncertainty.'}
            </p>
            {inspected.parent &&
              concepts.some((item) => item.id === inspected.parent) && (
                <button
                  type="button"
                  onClick={() => {
                    const parent = concepts.find(
                      (item) => item.id === inspected.parent,
                    );
                    if (!parent) {
                      return;
                    }

                    model.selectConcept(parent);
                    setDrawer(parent.id);
                  }}
                >
                  Inspect parser parent
                </button>
              )}
            <dl>
              {Object.entries(inspected.properties).map(([name, value]) => (
                <div key={name}>
                  <dt>{name}</dt>
                  <dd>
                    <pre>
                      {value === null && inspected.status !== 'parsed'
                        ? `Not evaluated (${inspected.status})`
                        : JSON.stringify(value, null, 2)}
                    </pre>
                  </dd>
                </div>
              ))}
            </dl>
            <p class="hint">
              {inspected.utf16.length} navigable source fragments.{' '}
              {inspected.utf16.length < inspected.spans.length &&
                'Some source mappings are unavailable.'}
            </p>
            <details>
              <summary>Source evidence</summary>
              <pre>{JSON.stringify(inspected.evidence, null, 2)}</pre>
            </details>
          </div>
        </SettingsDrawer>
      )}
    </section>
  );
}

function typeLabel(kind: string) {
  return (
    kind
      .split('/')
      .at(-1)
      ?.split('@', 1)[0]
      .replaceAll(/([a-z])([A-Z])/g, '$1 $2') ?? kind
  );
}
