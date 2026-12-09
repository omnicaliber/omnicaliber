import initialize, { type InitOutput } from '../generated/engine';
import wasmUrl from '../generated/engine_bg.wasm?url';

const state: { pending?: Promise<InitOutput> } = {};

export default async function init(): Promise<InitOutput> {
  state.pending ??= load();
  const pending = state.pending;
  try {
    return await pending;
  } catch (error) {
    if (state.pending === pending) {
      delete state.pending;
    }
    throw error;
  }
}

async function load(): Promise<InitOutput> {
  // Concurrent workers must not compete to write the same large HTTP cache entry.
  const response = await fetch(wasmUrl, { cache: 'no-store' });
  if (!response.ok) {
    throw new Error(`Could not load the analysis engine (${response.status}).`);
  }
  return initialize({ module_or_path: response });
}
