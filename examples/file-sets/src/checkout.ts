import { isEnabled } from './flags';

export function checkout(total: number): number {
  return isEnabled('half-price') ? total / 2 : total;
}
