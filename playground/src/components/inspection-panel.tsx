import { useRef, useState } from 'preact/hooks';
import type { Playground } from '../use-playground';
import { FindingsPanel } from './findings-panel';
import { OverlayPanel } from './overlay-panel';

export function InspectionPanel({ model }: { model: Playground }) {
  const [view, setView] = useState('results');
  const results = useRef<HTMLButtonElement>(null);
  const semantic = useRef<HTMLButtonElement>(null);
  const hasOverlay = ['text', 'images', 'audio', 'documents'].includes(
    model.file.kind,
  );
  return (
    <div class="inspection-panels" id="inspection">
      {hasOverlay && (
        <div
          class="source-tabs inspection-tabs"
          role="tablist"
          aria-label="Inspect source"
          onKeyDown={(event) => {
            if (
              !['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)
            ) {
              return;
            }
            event.preventDefault();
            let next =
              event.target === results.current ? 'semantic' : 'results';
            if (event.key === 'Home') {
              next = 'results';
            } else if (event.key === 'End') {
              next = 'semantic';
            }
            setView(next);
            (next === 'results' ? results : semantic).current?.focus();
          }}
        >
          <button
            ref={results}
            type="button"
            role="tab"
            id="inspection-tab-results"
            aria-controls="inspection-results"
            aria-selected={view === 'results'}
            tabIndex={view === 'results' ? 0 : -1}
            onClick={() => setView('results')}
          >
            Results
          </button>
          <button
            ref={semantic}
            type="button"
            role="tab"
            id="inspection-tab-semantic"
            aria-controls="inspection-semantic"
            aria-selected={view === 'semantic'}
            tabIndex={view === 'semantic' ? 0 : -1}
            onClick={() => setView('semantic')}
          >
            Semantic overlay
          </button>
        </div>
      )}
      {/* biome-ignore lint/a11y/useAriaPropsSupportedByRole: Text inputs use a tabpanel; other inputs use a group. */}
      <div
        id="inspection-results"
        role={hasOverlay ? 'tabpanel' : 'group'}
        aria-labelledby={hasOverlay ? 'inspection-tab-results' : undefined}
        hidden={hasOverlay && view !== 'results'}
      >
        <FindingsPanel
          entry={model.results[model.file.id]}
          files={model.files}
          selected={model.finding}
          busy={model.busy}
          kind={model.file.kind}
          onSelect={model.selectFinding}
        />
      </div>
      {hasOverlay && (
        <div
          id="inspection-semantic"
          role="tabpanel"
          aria-labelledby="inspection-tab-semantic"
          hidden={view !== 'semantic'}
        >
          <OverlayPanel model={model} />
        </div>
      )}
    </div>
  );
}
