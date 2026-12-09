import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { SourceRange } from '../types';
import type { Playground } from '../use-playground';
import { SourceTabs, type SourceView } from './source-tabs';
export function DocumentPanel({ model }: { model: Playground }) {
  const [dragging, setDragging] = useState(false);
  const [view, setView] = useState<SourceView>('original');
  const editor = useRef<HTMLTextAreaElement>(null);
  const mark = useRef<HTMLElement>(null);
  const { file, finding, concept } = model;
  const ranges = concept?.utf16 ?? (finding ? [finding.utf16] : []);
  const primary = ranges[0];
  let location = 'Select a finding or overlay item';
  if (finding) {
    location = `Line ${finding.line}, byte column ${finding.column}`;
  } else if (concept) {
    location = `${ranges.length} source fragments`;
  }
  function selectSource(event: { currentTarget: HTMLTextAreaElement }) {
    const { selectionStart: start, selectionEnd: end } = event.currentTarget;
    model.selectSource(start === end ? undefined : { start, end });
  }
  useEffect(() => {
    setView(finding || concept ? 'text' : 'original');
  }, [finding, concept, model.sourceNavigation]);
  useLayoutEffect(() => {
    if (!primary) {
      return;
    }

    editor.current?.setSelectionRange(primary.start, primary.end);
    if (view === 'text') {
      mark.current?.scrollIntoView({ block: 'nearest' });
    }
  }, [finding, concept, view]);
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: The toolbar file input provides the keyboard equivalent of dropping files.
    <section
      class={`document-panel ${dragging ? 'dragging' : ''}`}
      id="dropzone"
      onDragOver={(event) => {
        event.preventDefault();
        setDragging(true);
      }}
      onDragLeave={() => setDragging(false)}
      onDrop={(event) => {
        event.preventDefault();
        setDragging(false);
        if (event.dataTransfer) {
          void model.openFiles(event.dataTransfer.files);
        }
      }}
    >
      <div class="panel-heading">
        <h2>Source</h2>
      </div>
      <SourceTabs
        view={view}
        onChange={setView}
        originalLabel="Edit source"
        textLabel="Highlighted source"
      />
      <div
        id="source-original"
        role="tabpanel"
        aria-labelledby="source-tab-original"
        hidden={view !== 'original'}
      >
        <label class="sr-only" for="editor">
          Document source
        </label>
        <textarea
          disabled={model.busy}
          ref={editor}
          id="editor"
          spellcheck={false}
          value={file.source}
          onInput={(event) => model.edit(event.currentTarget.value)}
          onMouseUp={selectSource}
          onKeyUp={selectSource}
        />
      </div>
      <div
        id="source-text"
        class="source-view"
        role="tabpanel"
        aria-labelledby="source-tab-text"
        hidden={view !== 'text'}
      >
        <p class="source-view-note" id="location">
          {location}
        </p>
        {/* biome-ignore lint/a11y/noNoninteractiveTabindex: Keyboard users need to scroll long source evidence. */}
        <pre id="source" tabIndex={0}>
          {sourceParts(file.source, ranges).map((part) =>
            part.highlight ? (
              <mark
                key={part.start}
                ref={part.start === primary?.start ? mark : undefined}
              >
                {part.text}
              </mark>
            ) : (
              part.text
            ),
          )}
        </pre>
      </div>
    </section>
  );
}

function sourceParts(source: string, ranges: SourceRange[]) {
  const merged: SourceRange[] = [];
  // The Rust evidence mapper supplies fragments in source order.
  for (const range of ranges) {
    const previous = merged.at(-1);
    if (previous && range.start <= previous.end) {
      previous.end = Math.max(previous.end, range.end);
    } else {
      merged.push({ ...range });
    }
  }
  const parts = [];
  let end = 0;
  for (const range of merged) {
    parts.push(
      { start: end, text: source.slice(end, range.start), highlight: false },
      {
        start: range.start,
        text: source.slice(range.start, range.end),
        highlight: true,
      },
    );
    end = range.end;
  }
  parts.push({ start: end, text: source.slice(end), highlight: false });
  return parts;
}
