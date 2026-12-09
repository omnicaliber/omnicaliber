import { shortName } from '../checks';
import type { FileResult, Finding, SourceFile } from '../types';

export function FindingsPanel({
  entry,
  selected,
  busy,
  kind,
  onSelect,
}: {
  entry?: FileResult;
  selected?: Finding;
  busy: boolean;
  kind: SourceFile['kind'];
  onSelect: (finding: Finding) => void;
}) {
  const result = entry?.result;
  const media = entry?.media;
  const errors = [entry?.error, ...(result?.errors ?? [])].filter(Boolean);
  const incomplete = result?.coverage.some(
    (check) => check.status !== 'completed',
  );
  const count = result?.findings.length ?? 0;
  let status = 'Not run';
  let empty = 'Run checks to review this file.';
  if (busy && !entry) {
    status = 'Running checks';
    empty = 'Results will appear as files finish.';
  }
  if (incomplete || errors.length > 0) {
    status = 'Incomplete';
    empty =
      'No findings reported. Some checks did not complete; see run details.';
  } else if (result) {
    status = count
      ? `${count} ${count === 1 ? 'finding' : 'findings'}`
      : 'No findings';
    empty = 'No findings from the executed checks.';
  } else if (media?.scores) {
    status = 'Assessment ready';
  }
  return (
    <section class="results-panel" aria-label="Results">
      <div class="panel-heading">
        <h2>Results</h2>
        <span id="status" role="status">
          {status}
        </span>
      </div>
      {count > 0 && (
        <p class="results-guidance">
          Select a finding to highlight its source.
        </p>
      )}
      {!!entry?.skipped?.length && (
        <p class="hint" role="status">
          AI checks not run:{' '}
          {entry.skipped.map((id) => shortName(id)).join(', ')}. Configure an AI
          provider to include them.
        </p>
      )}
      <div id="findings">
        {result && count > 0
          ? result.findings.map((finding) => (
              <button
                type="button"
                class="finding"
                key={`${finding.rule_id}:${finding.check_id}:${finding.utf16.start}:${finding.utf16.end}`}
                aria-pressed={selected === finding}
                onClick={() => onSelect(finding)}
              >
                <small class="finding-meta">
                  <span class={`severity severity-${finding.severity}`}>
                    {finding.severity}
                  </span>
                  <span>
                    {['documents', 'audio', 'images'].includes(kind)
                      ? 'Text line'
                      : 'Line'}{' '}
                    {finding.line}
                  </span>
                  {finding.accepted && <span>accepted</span>}
                  {finding.low_confidence && (
                    <span>below confidence threshold</span>
                  )}
                </small>
                <strong class="finding-title">
                  {shortName(finding.rule_id)}
                </strong>
                <span class="finding-message">{finding.message}</span>
                {finding.structured && (
                  <span class="finding-location">
                    Field {finding.structured.field_pointer || '/'}
                    {finding.structured.coarse
                      ? ' · approximate source range'
                      : ''}
                  </span>
                )}
              </button>
            ))
          : !media?.scores && <p class="empty">{empty}</p>}
      </div>
      <div id="errors" role="alert">
        {errors.join('\n')}
      </div>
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
          <summary>
            Run details
            {incomplete || errors.length > 0 ? ' · incomplete checks' : ''}
          </summary>
          {result && (
            <>
              <h3>Check coverage</h3>
              <ul id="coverage">
                {entry.skipped?.map((id) => (
                  <li key={id}>
                    <strong>{shortName(id)}</strong>: not run · AI provider
                    unavailable<code>{id}</code>
                  </li>
                ))}
                {result.coverage.map((check) => (
                  <li key={check.rule_id}>
                    <strong>{shortName(check.rule_id)}</strong>:{' '}
                    {check.status.replaceAll('_', ' ')}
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
