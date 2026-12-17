import type { SourceFile } from './types';

function uploadPath(file: File) {
  return file.webkitRelativePath || file.name;
}

export async function readFiles(incoming: FileList | File[]) {
  const files: Omit<SourceFile, 'id'>[] = [];
  const errors: string[] = [];
  const selection = [...incoming];
  // Count before the size, format and queue limits can hide a duplicate.
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const file of selection) {
    const name = uploadPath(file);
    if (seen.has(name)) {
      duplicates.add(name);
    }
    seen.add(name);
  }
  for (const name of duplicates) {
    errors.push(`Duplicate path ${name}. Load one copy of this file.`);
  }
  for (const file of selection.slice(0, 10)) {
    const name = uploadPath(file);
    const project = { duplicate: duplicates.has(name) };
    const extension = file.name.split('.').at(-1)?.toLowerCase() ?? '';
    const formats: [RegExp, SourceFile['kind']][] = [
      [
        /^(txt|md|markdown|mdx|rs|js|jsx|mjs|cjs|ts|mts|cts|tsx|py|pyi|toml)$/,
        'text',
      ],
      [/^(json|jsonl|yaml|yml|csv)$/, 'records'],
      [/^(pdf|docx)$/, 'documents'],
      [/^(png|jpg|jpeg)$/, 'images'],
      [/^(wav|mp3|ogg|m4a|webm|flac|aac)$/, 'audio'],
    ];
    const kind = formats.find(([pattern]) => pattern.test(extension))?.[1];
    if (!kind) {
      errors.push(`${name}: unsupported file type.`);
      continue;
    }
    const isText = kind === 'text' || kind === 'records';
    if (file.size > (isText ? 256 : 10 * 1024) * 1024) {
      errors.push(`${name}: exceeds ${isText ? '256 KiB' : '10 MiB'}.`);
      continue;
    }
    if (!isText) {
      files.push({ name, project, kind, blob: file, source: '' });
      continue;
    }
    try {
      files.push({
        name,
        project,
        kind,
        format: extension === 'yml' ? 'yaml' : extension,
        source: new TextDecoder('utf-8', { fatal: true }).decode(
          await file.arrayBuffer(),
        ),
      });
    } catch {
      errors.push(`${name}: could not read valid UTF-8.`);
    }
  }
  if (selection.length > 10) {
    errors.push('Only the first 10 files were considered.');
  }
  return { files, errors };
}
export function download(name: string, value: unknown) {
  const url = URL.createObjectURL(
    new Blob([JSON.stringify(value, null, 2)], { type: 'application/json' }),
  );
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
