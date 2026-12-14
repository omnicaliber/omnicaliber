import type { SourceFile } from './types';

export async function readFiles(incoming: FileList | File[]) {
  const files: Omit<SourceFile, 'id'>[] = [];
  const errors: string[] = [];
  for (const file of [...incoming].slice(0, 10)) {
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
      errors.push(`${file.name}: unsupported file type.`);
      continue;
    }
    const isText = kind === 'text' || kind === 'records';
    if (file.size > (isText ? 256 : 10 * 1024) * 1024) {
      errors.push(`${file.name}: exceeds ${isText ? '256 KiB' : '10 MiB'}.`);
      continue;
    }
    if (!isText) {
      files.push({ name: file.name, kind, blob: file, source: '' });
      continue;
    }
    try {
      files.push({
        name: file.name,
        kind,
        format: extension === 'yml' ? 'yaml' : extension,
        source: new TextDecoder('utf-8', { fatal: true }).decode(
          await file.arrayBuffer(),
        ),
      });
    } catch {
      errors.push(`${file.name}: could not read valid UTF-8.`);
    }
  }
  if (incoming.length > 10) {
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
