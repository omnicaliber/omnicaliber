import { useRef } from 'preact/hooks';

export type SourceView = 'original' | 'text';
export function SourceTabs({
  view,
  onChange,
  originalLabel,
  textLabel,
}: {
  view: SourceView;
  onChange: (view: SourceView) => void;
  originalLabel: string;
  textLabel: string;
}) {
  const original = useRef<HTMLButtonElement>(null);
  const text = useRef<HTMLButtonElement>(null);
  return (
    <div
      class="source-tabs"
      role="tablist"
      aria-label="Source view"
      onKeyDown={(event) => {
        if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) {
          return;
        }
        event.preventDefault();
        let next: SourceView =
          event.target === original.current ? 'text' : 'original';
        if (event.key === 'Home') {
          next = 'original';
        } else if (event.key === 'End') {
          next = 'text';
        }
        onChange(next);
        (next === 'original' ? original : text).current?.focus();
      }}
    >
      <button
        ref={original}
        id="source-tab-original"
        type="button"
        role="tab"
        aria-selected={view === 'original'}
        aria-controls="source-original"
        tabIndex={view === 'original' ? 0 : -1}
        onClick={() => onChange('original')}
      >
        {originalLabel}
      </button>
      <button
        ref={text}
        id="source-tab-text"
        type="button"
        role="tab"
        aria-selected={view === 'text'}
        aria-controls="source-text"
        tabIndex={view === 'text' ? 0 : -1}
        onClick={() => onChange('text')}
      >
        {textLabel}
      </button>
    </div>
  );
}
