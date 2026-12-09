export interface Range {
  start: number;
  end: number;
}
export interface Finding {
  producer: { runner: 'browser' };
  rule_id: string;
  message: string;
  utf16: Range;
  related: Range[];
  structured?: {
    field_pointer: string;
    record_id?: string;
    record_line?: number;
    coarse: boolean;
  };
}
export interface Report {
  findings: Finding[];
  errors: string[];
  evidence?: unknown;
}
export interface Segment extends Range {
  label: string;
  box?: { x: number; y: number; width: number; height: number };
  page?: number;
  time?: [number, number];
  confidence?: number;
}
export interface Extraction {
  text: string;
  segments: Segment[];
  omissions: string[];
  width?: number;
  height?: number;
}
export interface Score {
  label: string;
  score: number;
}
export type Request =
  | { task: 'audio'; samples: Float32Array }
  | { task: 'chart'; pixels: Uint8ClampedArray; width: number; height: number }
  | { task: 'compare'; statement: string; reference: string };
export interface Result {
  report?: Report;
  extraction?: Extraction;
  scores?: Score[];
  model?: string;
  elapsed?: number;
}
export type Response =
  | { progress: string }
  | { error: string }
  | { result: Result };
