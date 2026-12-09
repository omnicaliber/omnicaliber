import docxSample from '../../examples/docx/sample.docx?url&no-inline';
import chartSample from '../../examples/embedded-images/pie-chart.png?no-inline';
import { acronymOptions, examples, initialSettings } from './config';
import { sampleImage } from './live/extract';
import { walkthroughs } from './showcase';
import type { Settings, SourceFile } from './types';

export const samples = {
  ...Object.fromEntries(
    Object.entries(examples).map(([id, sample]) => [id, sample.label]),
  ),
  records: 'JSONL · Invalid dates and numeric bounds',
  pdf: 'PDF · Check extracted text',
  docx: 'DOCX · Check extracted text',
  ocr: 'Image · Read and check text',
  'brand-ad': 'Image · Brand wording and claim candidates',
  chart: 'Image · Classify a chart',
  audio: 'Audio · Transcribe and check speech',
  relationships: 'Two passages · Conflicting refund terms',
};
export async function loadExample(
  id: string,
): Promise<{ file: Omit<SourceFile, 'id'>; settings: Settings }> {
  const settings: Settings = {
    ...initialSettings,
    enabled: [...initialSettings.enabled],
    options: { ...initialSettings.options },
    policies: {},
  };
  if (Object.hasOwn(examples, id)) {
    const sample = examples[id as keyof typeof examples];
    if (id === 'suppression') {
      settings.enabled = [
        ...initialSettings.enabled.filter(
          (rule) => rule !== 'omnicaliber/em-dash-frequency',
        ),
        'omnicaliber/no-em-dash',
      ];
    }
    const acronyms = acronymOptions[id as keyof typeof examples];
    if (acronyms !== undefined) {
      settings.options['omnicaliber/acronym-expansion'] = acronyms;
    }
    return {
      file: { name: `${id}.md`, kind: 'text', source: sample.source },
      settings,
    };
  }
  if (id === 'records') {
    const policy = JSON.parse(walkthroughs.records.policy) as {
      rules: Record<string, { options: unknown }>;
    };

    settings.options = {
      ...settings.options,
      ...Object.fromEntries(
        Object.entries(policy.rules).map(([key, value]) => [
          key,
          JSON.stringify(value.options, null, 2),
        ]),
      ),
    };
    return {
      file: {
        kind: 'records',
        name: 'bounds.jsonl',
        format: 'jsonl',
        source: walkthroughs.records.source
          .split('\n')
          .map((line, index) =>
            line.startsWith('{')
              ? `{"id":"record-${index + 1}",${line.slice(1)}`
              : line,
          )
          .join('\n'),
      },
      settings,
    };
  }
  if (id === 'relationships') {
    settings.enabled.push('browser/compare-passages');
    return {
      file: {
        name: 'Refund policy comparison',
        kind: 'relationships',
        source: 'Refunds are available for 30 days.',
        reference: 'Refunds are available for 14 days.',
      },
      settings,
    };
  }
  let blob: File;
  if (id === 'ocr' || id === 'brand-ad') {
    blob = await sampleImage(id === 'brand-ad');
    if (id === 'brand-ad') {
      settings.enabled = ['omnicaliber/preferred-terms'];
      settings.options = {
        'omnicaliber/preferred-terms': JSON.stringify({
          terms: { blacklist: 'subscriber list', guarantees: 'aims for' },
        }),
      };
    }
  } else {
    const assets: Record<string, [string, string]> = {
      chart: [chartSample, 'pie-chart.png'],
      audio: ['./samples/repeated-prose.wav', 'repeated-prose.wav'],
      docx: [docxSample, 'sample.docx'],
      pdf: [walkthroughs.documents.download, 'release-draft.pdf'],
    };
    const [url, name] = assets[id];
    const response = await fetch(url);
    if (!response.ok) {
      throw new Error(
        'The example could not be loaded. Try again or upload a file.',
      );
    }
    blob = new File([await response.blob()], name);
  }
  if (id === 'chart') {
    settings.enabled.push('browser/chart-type');
  }
  return {
    file: {
      name: blob.name,
      kind: mediaKind(id),
      blob,
      source: '',
    },
    settings,
  };
}

function mediaKind(id: string): SourceFile['kind'] {
  if (id === 'audio') {
    return 'audio';
  }
  return ['chart', 'ocr', 'brand-ad'].includes(id) ? 'images' : 'documents';
}
