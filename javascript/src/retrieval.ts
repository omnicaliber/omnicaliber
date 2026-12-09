import { createRequire } from 'node:module';

const native: {
  searchCorpus(sourcesJson: string, query: string, limit: number): string;
  selectCorpus(sourcesJson: string, passages: number[]): string;
} = createRequire(import.meta.url)('../native.node');

export const searchCorpus = native.searchCorpus;
export const selectCorpus = native.selectCorpus;
