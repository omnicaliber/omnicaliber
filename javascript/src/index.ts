export { Document, type Location, type Node } from './document.ts';
export {
  FrequencyPolicy,
  type FrequencyResult,
  type Occurrence,
  ProseView,
} from './prose.ts';
export { searchCorpus, selectCorpus } from './retrieval.ts';
export {
  EmDashFrequency,
  emDashLocations,
  type Finding,
  type Frequency,
  lint,
  NoEmDash,
  type Rule,
} from './rules.ts';
export {
  listRules,
  type RuleCatalogEntry,
  type RunResult,
  run,
} from './run.ts';
export { compareDates, compareDecimal } from './scalars.ts';
export { WorkerDecisions } from './worker.ts';
