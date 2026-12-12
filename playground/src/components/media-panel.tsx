import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { Playground } from '../use-playground';
import { PdfPreview } from './pdf-preview';
import { SourceTabs } from './source-tabs';

export function MediaPanel({ model }: { model: Playground }) {
  const { file, finding, concept } = model;
  const entry = model.results[file.id];
  const media = entry?.media;
  const [preview, setPreview] = useState('');
  const [view, setView] = useState<'original' | 'text'>('original');
  const audio = useRef<HTMLAudioElement>(null);
  const evidence = useRef<HTMLPreElement>(null);
  const isExtracted = file.kind !== 'records';
  const hasText = Boolean(media?.text);
  let textPlaceholder = 'Run checks to extract and review the text.';
  if (model.busy) {
    textPlaceholder = 'Extracting text…';
  } else if (entry) {
    textPlaceholder = 'No text was extracted. Review the results for details.';
  }
  const hasTabs = file.kind !== 'relationships';
  useEffect(() => {
    if (!file.blob) {
      return;
    }
    const url = URL.createObjectURL(file.blob);
    setPreview(url);
    return () => URL.revokeObjectURL(url);
  }, [file.blob]);
  useEffect(() => {
    if (media?.text && file.kind !== 'images') {
      setView('text');
    }
  }, [media, file.kind]);
  useEffect(() => {
    if (finding || concept) {
      setView(file.kind === 'images' ? 'original' : 'text');
    }
  }, [finding, concept, file.kind, model.sourceNavigation]);
  useLayoutEffect(() => {
    if (view === 'text' && (finding || concept)) {
      evidence.current
        ?.querySelector('mark')
        ?.scrollIntoView({ block: 'nearest' });
    }
  }, [finding, concept, view]);
  const ranges =
    concept?.utf16 ??
    (finding ? [finding.utf16, ...(finding.related ?? [])] : []);
  const segments =
    media?.extraction?.segments.filter((segment) =>
      ranges.some(
        (range) => segment.start < range.end && range.start < segment.end,
      ),
    ) ?? [];
  return (
    <section class="document-panel media-input" aria-label="Source">
      <div class="panel-heading">
        <h2>Source</h2>
        {!isExtracted && <span>Editable records</span>}
      </div>
      {hasTabs && (
        <SourceTabs
          view={view}
          onChange={setView}
          originalLabel={isExtracted ? 'Original file' : 'Edit source'}
          textLabel={isExtracted ? 'Extracted text' : 'Source evidence'}
        />
      )}
      {/* biome-ignore lint/a11y/useAriaPropsSupportedByRole: Both runtime roles support aria-labelledby; passages have no tab label. */}
      <div
        id="source-original"
        class="source-view"
        role={hasTabs ? 'tabpanel' : 'group'}
        aria-labelledby={hasTabs ? 'source-tab-original' : undefined}
        hidden={hasTabs && view !== 'original'}
      >
        {file.kind === 'records' && (
          <label>
            <span class="sr-only">Record source</span>
            <textarea
              id="record-source"
              spellcheck={false}
              value={file.source}
              disabled={model.busy}
              onInput={(event) => model.edit(event.currentTarget.value)}
            />
          </label>
        )}
        {file.kind === 'relationships' && (
          <>
            <label>
              Approved reference
              <textarea
                value={file.reference}
                disabled={model.busy}
                onInput={(event) => model.edit(event.currentTarget.value, true)}
              />
            </label>
            <label>
              Statement to check
              <textarea
                value={file.source}
                disabled={model.busy}
                onInput={(event) => model.edit(event.currentTarget.value)}
              />
            </label>
          </>
        )}
        {preview && file.kind === 'images' && (
          <div class="image-evidence">
            <a href={preview} target="_blank" rel="noreferrer">
              <img src={preview} alt="Selected file for analysis" />
            </a>
            {media?.extraction?.width && (
              <svg
                viewBox={`0 0 ${media.extraction.width} ${media.extraction.height}`}
                role="img"
                aria-label="Image boxes supporting the selected item"
              >
                {segments.map(
                  (segment, index) =>
                    segment.box && (
                      <rect
                        key={index}
                        x={segment.box.x}
                        y={segment.box.y}
                        width={segment.box.width}
                        height={segment.box.height}
                      />
                    ),
                )}
              </svg>
            )}
          </div>
        )}
        {preview && file.kind === 'audio' && (
          <audio ref={audio} controls src={preview}>
            <track kind="captions" />
            Your browser cannot play this audio.
          </audio>
        )}
        {file.kind === 'documents' && (
          <div class="original-document">
            <div class="original-file-meta">
              <span>
                {file.blob &&
                  `${Math.max(1, Math.round(file.blob.size / 1024))} KiB`}
              </span>
              {preview && (
                <a href={preview} target="_blank" rel="noreferrer">
                  Open original file ↗
                </a>
              )}
            </div>
            {preview && file.name.toLowerCase().endsWith('.pdf') ? (
              view === 'original' &&
              file.blob && (
                <PdfPreview
                  file={file.blob}
                  initialPage={segments[0]?.page ?? 1}
                  segments={segments}
                />
              )
            ) : (
              <p class="empty">
                Open the original document in its viewer. Use Extracted text to
                review the text checked here.
              </p>
            )}
          </div>
        )}
      </div>
      {hasTabs && (
        <div
          id="source-text"
          class="source-view"
          role="tabpanel"
          aria-labelledby="source-tab-text"
          hidden={view !== 'text'}
        >
          {hasText ? (
            <>
              <p class="source-view-note">
                {isExtracted
                  ? 'Text used by the checks. Formatting and layout may differ from the original.'
                  : 'Original source with the selected finding highlighted.'}
              </p>
              {/* biome-ignore lint/a11y/noNoninteractiveTabindex: Keyboard users need to scroll source evidence. */}
              <pre ref={evidence} class="lab-evidence" tabIndex={0}>
                <Evidence text={media?.text ?? ''} ranges={ranges} />
              </pre>
            </>
          ) : (
            <p class="empty">{textPlaceholder}</p>
          )}
        </div>
      )}
      {segments.length > 0 && (
        <div class="source-locations">
          <span>Selected source</span>
          <ul class="segment-list">
            {segments.map((segment, index) => (
              <li key={index}>
                {segment.label}
                {segment.page &&
                  !segment.label
                    .toLowerCase()
                    .includes(`page ${segment.page}`) &&
                  ` · page ${segment.page}`}
                {segment.time && (
                  <button
                    type="button"
                    onClick={() => {
                      setView('original');
                      if (audio.current && segment.time) {
                        audio.current.currentTime = segment.time[0];
                      }
                    }}
                  >
                    Seek to {segment.time[0].toFixed(1)}s
                  </button>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
function Evidence({
  text,
  ranges,
}: {
  text: string;
  ranges: { start: number; end: number }[];
}) {
  const points = [
    ...new Set([
      0,
      text.length,
      ...ranges.flatMap((range) => [range.start, range.end]),
    ]),
  ]
    .filter((point) => point >= 0 && point <= text.length)
    .toSorted((a, b) => a - b);
  return (
    <>
      {points.slice(0, -1).map((start, index) => {
        const end = points[index + 1];
        return ranges.some(
          (range) => start < range.end && range.start < end,
        ) ? (
          <mark key={start}>{text.slice(start, end)}</mark>
        ) : (
          <span key={start}>{text.slice(start, end)}</span>
        );
      })}
    </>
  );
}
