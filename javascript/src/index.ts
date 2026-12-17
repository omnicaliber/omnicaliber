export { Document, type Location, type Node } from './document.ts';
export {
  evaluateOrdering,
  type OrderingCheck,
  type OrderingEvent,
  type OrderingMetric,
  type OrderingReport,
} from './ordering.ts';
export {
  FrequencyPolicy,
  type FrequencyResult,
  type Occurrence,
  ProseView,
} from './prose.ts';
export { searchCorpus, selectCorpus } from './retrieval.ts';
export {
  type BuiltinRule,
  EmDashFrequency,
  type Finding,
  type Frequency,
  NoEmDash,
  type Rule,
} from './rules.ts';
export {
  checkFile,
  listRules,
  type RuleCatalogEntry,
  type RuleService,
  type RunFragment,
  type RunResult,
  run,
} from './run.ts';
export { compareDates, compareDecimal } from './scalars.ts';
export { WorkerDecisions } from './worker.ts';
