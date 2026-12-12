import { useMemo } from 'preact/hooks';
import { shortName } from '../checks';
import type { Extraction } from '../live/types';
import { excerpts, outcome, type Stopped, statusText } from '../results';
import type {
  FileResult,
  Finding,
  RelatedLocation,
  SourceFile,
  SourceLocation,
} from '../types';

// Each chain of extraction steps behind the text a finding cites.
function extractionPaths(finding: Finding, extraction?: Extraction) {
  const ranges = [finding.utf16, ...(finding.related ?? [])];
  const paths = (extraction?.segments ?? [])
    .filter((segment) =>
      ranges.some(
        (range) => segment.start < range.end && range.start < segment.end,
      ),
    )
    .map((segment) => segment.derivations.join(' → '));
  return [...new Set(paths)];
}

// Engine messages are clauses; leave one that opens with code unchanged.
const sentence = (message: string) =>
  /^[a-z]+\s/.test(message)
    ? message[0].toUpperCase() + message.slice(1)
    : message;

// Derived text has its own lines, so don't present them as the file's.
const lineLabel = (kind: SourceFile['kind'], line: number) =>
  `${['documents', 'audio', 'images'].includes(kind) ? 'Text line' : 'Line'} ${line}`;

// Show both sides of a comparison, so the reader needn't switch files.
function LinkedText({
  related,
  files,
}: {
  related: RelatedLocation[];
  files: SourceFile[];
}) {
  return (
    <>
      {excerpts(related, files).map((excerpt) => (
        <span
          class="linked-text"
          key={`${excerpt.path}:${excerpt.line}:${excerpt.text}`}
        >
          <span class="result-heading">
            <span>{excerpt.path}</span>
            <span class="result-line">Line {excerpt.line}</span>
          </span>
          <code>{excerpt.text}</code>
          {excerpt.omitted > 0 && (
            <span>
              {excerpt.omitted} more {excerpt.omitted === 1 ? 'line' : 'lines'}
            </span>
          )}
        </span>
      ))}
    </>
  );
}

function StoppedItem({
  item,
  files,
  kind,
  selected,
  onSelect,
}: {
  item: Stopped;
  files: SourceFile[];
  kind: SourceFile['kind'];
  selected?: SourceLocation;
  onSelect: (location: SourceLocation) => void;
}) {
  const { location } = item;
  const body = (
    <>
      {(item.rules.length > 0 || location) && (
        <span class="result-heading">
          <strong class="finding-title">
            {item.rules.map((id) => shortName(id)).join(', ')}
          </strong>
          {location && (
            <span class="result-line">{lineLabel(kind, location.line)}</span>
          )}
        </span>
      )}
      <span class="finding-message">{sentence(item.message)}</span>
      <LinkedText related={item.related_locations} files={files} />
    </>
  );
  return location ? (
    <button
      type="button"
      class="result-item"
      aria-pressed={selected === location}
      onClick={() => onSelect(location)}
    >
      {body}
    </button>
  ) : (
    <div class="result-item">{body}</div>
  );
}

export function FindingsPanel({
  entry,
  files,
  selected,
  busy,
  kind,
  onSelect,
}: {
  entry?: FileResult;
  files: SourceFile[];
  selected?: SourceLocation;
  busy: boolean;
  kind: SourceFile['kind'];
  onSelect: (location: SourceLocation) => void;
}) {
  const result = entry?.result;
  const media = entry?.media;
  const { undetermined, failed } = useMemo(() => outcome(entry), [entry]);
  const findings = result?.findings ?? [];
  const skipped = entry?.skipped ?? [];
  let empty = 'Run checks to review this file.';
  if (busy && !entry) {
    empty = 'Results will appear as files finish.';
  } else if (undetermined.length + failed.length + skipped.length > 0) {
    empty = 'No findings from the checks that finished.';
  } else if (result) {
    empty = 'No findings. Every check finished.';
  }
  // Without a result, the failure below is the whole story.
  const shouldShowEmpty =
    findings.length === 0 && !media?.scores && (!!result || !entry);
  return (
    <section class="results-panel" aria-label="Results">
      <div class="panel-heading">
        <h2>Results</h2>
        <span id="status" role="status">
          {busy && !entry ? 'Running checks' : statusText(entry)}
        </span>
      </div>
      {shouldShowEmpty && <p class="empty">{empty}</p>}
      <div id="findings">
        {findings.length > 0 && (
          <div class="result-group">
            <h3>Findings</h3>
            <p class="result-note">Select a finding to highlight its source.</p>
            {findings.map((finding) => (
              <button
                type="button"
                class="finding result-item"
                key={`${finding.rule_id}:${finding.finding_code}:${finding.utf16.start}:${finding.utf16.end}`}
                aria-pressed={selected === finding}
                onClick={() => onSelect(finding)}
              >
                <span class="result-heading">
                  <strong class="finding-title">
                    {shortName(finding.rule_id)}
                  </strong>
                  <span class={`severity severity-${finding.severity}`}>
                    {finding.severity}
                  </span>
                  <span class="result-line">
                    {lineLabel(kind, finding.line)}
                  </span>
                </span>
                <span class="finding-message">{sentence(finding.message)}</span>
                <LinkedText
                  related={finding.related_locations ?? []}
                  files={files}
                />
                {(finding.accepted || finding.low_confidence) && (
                  <span class="finding-location">
                    {[
                      finding.accepted && 'Accepted by the baseline',
                      finding.low_confidence && 'Below confidence threshold',
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </span>
                )}
                {extractionPaths(finding, media?.extraction).map((path) => (
                  <span class="finding-location" key={path}>
                    Extracted by {path}
                  </span>
                ))}
                {finding.structured && (
                  <span class="finding-location">
                    Field {finding.structured.field_pointer || '/'}
                    {finding.structured.coarse
                      ? ' · approximate source range'
                      : ''}
                  </span>
                )}
              </button>
            ))}
          </div>
        )}
      </div>
      {undetermined.length > 0 && (
        <div class="result-group" id="undetermined">
          <h3>Not determined</h3>
          <p class="result-note">
            The AI model ran but wasn’t sure enough to pass or report these.
            Review them yourself.
          </p>
          {undetermined.map((item, index) => (
            <StoppedItem
              key={index}
              item={item}
              files={files}
              kind={kind}
              selected={selected}
              onSelect={onSelect}
            />
          ))}
        </div>
      )}
      <div id="errors" role="alert">
        {failed.length > 0 && (
          <div class="result-group result-failed">
            <h3>Couldn’t finish</h3>
            <p class="result-note">
              Something went wrong, so problems here may go unreported.
            </p>
            {failed.map((item, index) => (
              <StoppedItem
                key={index}
                item={item}
                files={files}
                kind={kind}
                selected={selected}
                onSelect={onSelect}
              />
            ))}
          </div>
        )}
      </div>
      {entry?.notRun && <p class="empty">{entry.notRun}</p>}
      {skipped.length > 0 && (
        <div class="result-group" id="not-run">
          <h3>Not run</h3>
          <p class="result-note">
            <span class="check-names">
              {skipped.map((id) => shortName(id)).join(', ')}
            </span>{' '}
            {skipped.length === 1 ? 'needs' : 'need'} an AI provider. Set one up
            in AI settings, then run checks again.
          </p>
        </div>
      )}
      {media?.scores && (
        <div class="model-assessment">
          <h3>Model assessment</h3>
          <p class="hint">
            Experimental label scores; not a policy verdict or factual
            verification.
          </p>
          <dl class="score-list">
            {media.scores.map((score) => (
              <div key={score.label}>
                <dt>{score.label}</dt>
                <dd>{(score.score * 100).toFixed(1)}%</dd>
              </div>
            ))}
          </dl>
          <p class="hint">
            Evidence:{' '}
            {kind === 'images'
              ? 'the whole image; no defect location is inferred.'
              : 'both complete passages.'}
          </p>
        </div>
      )}
      {entry && (
        <details class="run-details">
          <summary>Run details</summary>
          {result && (
            <>
              <h3>Check coverage</h3>
              <ul id="coverage">
                {skipped.map((id) => (
                  <li key={id}>
                    <strong>{shortName(id)}</strong>: not run · AI provider
                    unavailable<code>{id}</code>
                  </li>
                ))}
                {result.coverage.map((check) => (
                  <li key={check.rule_id}>
                    <strong>{shortName(check.rule_id)}</strong>:{' '}
                    {check.status.replaceAll('_', ' ')}
                    {undetermined
                      .filter((item) => item.rules.includes(check.rule_id))
                      .map((item, index) => (
                        <span class="result-scores" key={index}>
                          {item.location &&
                            `${lineLabel(kind, item.location.line)}: `}
                          {item.detail}
                        </span>
                      ))}
                    <code>{check.rule_id}</code>
                  </li>
                ))}
              </ul>
            </>
          )}
          {media && (
            <>
              <h3>Extraction scope</h3>
              {media.notes.map((note, index) => (
                <p key={index}>{note}</p>
              ))}
              {media.model && <p>Model: {media.model}</p>}
              <dl class="provenance">
                <dt>Input SHA-256</dt>
                <dd>{media.snapshot}</dd>
              </dl>
            </>
          )}
        </details>
      )}
    </section>
  );
}
