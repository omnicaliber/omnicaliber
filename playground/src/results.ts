import type {
  FileResult,
  RelatedLocation,
  SourceFile,
  Unresolved,
} from './types';

// One stopped evaluation, however many checks it affected.
export interface Stopped extends Omit<Unresolved, 'rule_id'> {
  rules: string[];
}

export interface Outcome {
  undetermined: Stopped[];
  failed: Stopped[];
}

// Separate checks that ran without a conclusion from work that failed.
export function outcome(entry?: FileResult): Outcome {
  const stopped = new Map<string, Stopped>();
  const unresolved = entry?.result?.unresolved ?? [];
  for (const { rule_id: rule, ...failure } of unresolved) {
    // Request IDs help match accounting records; exports keep them.
    const item = {
      ...failure,
      message: failure.message.replaceAll(
        / \[(?:origin )?request [^\]]*\]/g,
        '',
      ),
    };
    const key = JSON.stringify([
      item.status,
      item.message,
      item.location,
      item.detail,
    ]);
    const known = stopped.get(key) ?? { ...item, rules: [] };
    if (rule && !known.rules.includes(rule)) {
      known.rules.push(rule);
    }
    stopped.set(key, known);
  }
  const undetermined: Stopped[] = [];
  const failed: Stopped[] = [];
  for (const item of stopped.values()) {
    (item.status === 'failed' ? failed : undetermined).push(item);
  }
  // A provider failure reaches both the run and the check it stopped.
  const messages = new Set(entry?.error?.split('\n').filter(Boolean));
  for (const message of messages) {
    if (failed.every((item) => !item.message.includes(message))) {
      failed.push({
        rules: [],
        stage: 'input',
        status: 'failed',
        message,
        detail: null,
        related_locations: [],
        location: null,
      });
    }
  }
  return { undetermined, failed };
}

export interface Excerpt {
  path: string;
  line: number;
  text: string;
  omitted: number;
}
const excerptLines = 12;

// The text that a result cites in other loaded files. Names must be unique,
// as they must be for the engine to resolve them.
export function excerpts(
  related: RelatedLocation[],
  files: SourceFile[],
): Excerpt[] {
  const found: Excerpt[] = [];
  for (const { CrossArtifact: cited } of related) {
    const matches = files.filter((file) => file.name === cited?.artifact.path);
    if (!cited?.anchor || matches.length !== 1) {
      continue;
    }
    const bytes = new TextEncoder().encode(matches[0].source);
    const decode = (start: number, end: number) =>
      new TextDecoder().decode(bytes.subarray(start, end));
    const lines = decode(cited.anchor.start, cited.anchor.end)
      .trimEnd()
      .split('\n');
    found.push({
      path: cited.artifact.path,
      line: decode(0, cited.anchor.start).split('\n').length,
      text: lines.slice(0, excerptLines).join('\n'),
      omitted: Math.max(0, lines.length - excerptLines),
    });
  }
  return found;
}

// What happened to one file, for its heading and its place in the file list.
export function statusText(entry?: FileResult): string {
  if (!entry || entry.notRun) {
    return 'Not run';
  }
  const { undetermined, failed } = outcome(entry);
  const findings = entry.result?.findings.length ?? 0;
  const parts = [];
  if (findings) {
    parts.push(`${findings} ${findings === 1 ? 'finding' : 'findings'}`);
  }
  if (undetermined.length > 0) {
    parts.push(`${undetermined.length} not determined`);
  }
  if (failed.length > 0) {
    parts.push(`${failed.length} failed`);
  }
  if (entry.skipped?.length) {
    parts.push(`${entry.skipped.length} not run`);
  }
  if (parts.length > 0) {
    return parts.join(' · ');
  }
  if (entry.result) {
    return entry.result.coverage.every((check) => check.status === 'completed')
      ? 'No findings'
      : 'Incomplete';
  }
  return entry.media?.scores ? 'Assessment ready' : 'Incomplete';
}
