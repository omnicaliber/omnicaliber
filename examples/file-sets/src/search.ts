import { isEnabled } from './flags';

export function search(query: string): string {
  return isEnabled('fuzzy-search') ? `~${query}` : query;
}
