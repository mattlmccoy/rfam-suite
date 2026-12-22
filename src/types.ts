export type RunState = "not_installed" | "stopped" | "starting" | "running" | "external" | "crashed";

export interface SettingDef {
  key: string;
  label: string;
  help?: string | null;
  env?: string | null;
  arg?: string | null;
  default?: string | null;
  kind: string;
  value: string;
}

export interface ToolView {
  id: string;
  name: string;
  step: string;
  kind: "operator" | "link" | "page";
  summary: string;
  note?: string | null;
  url?: string | null;
  supported: boolean;
  pinned: boolean;
  source: string;
  port?: number | null;
  state: RunState;
  crash?: string | null;
  current?: string | null;
  previous?: string | null;
  data_dir: string;
  dev_path?: string | null;
  hidden: boolean;
  settings: SettingDef[];
  has_prereqs: boolean;
  working: boolean;
}

export interface StepDef {
  id: string;
  name: string;
  summary: string;
}

export interface Overview {
  steps: StepDef[];
  tools: ToolView[];
  platform: string;
  home: string;
}

export interface Release {
  version: string;
  tag: string;
  date?: string | null;
  notes: string;
  physics: boolean;
}

export interface UpdateInfo {
  id: string;
  current?: string | null;
  latest?: Release | null;
  newer: boolean;
  error?: string | null;
}

export interface ToolSettings {
  values: Record<string, string>;
  data_dir?: string | null;
  dev_path?: string | null;
  hidden: boolean;
}

export type CheckStatus = "ok" | "warn" | "fail" | "unknown";
export interface Check {
  group: string;
  label: string;
  status: CheckStatus;
  detail: string;
  fix?: string | null;
}

/** One running program as the health monitor last saw it (src-tauri/src/health.rs). */
export interface HealthRow {
  id: string;
  name: string;
  status: "ok" | "warn" | "fail";
  states: string[];
  problems: string[];
  latency_ms: number | null;
  uptime_s: number | null;
  mem_mb: number | null;
  mem_rate: number | null;
}
export interface HealthEvent {
  when: string;
  level: "ok" | "info" | "alert";
  name: string;
  text: string;
}
export interface HealthNow {
  at: string;
  rows: HealthRow[];
  events: HealthEvent[];
}

export type BuildStepId = "simulate" | "slice" | "print" | "sinter" | "measure";
export type BuildStepState = "done" | "running" | "failed" | "next" | "empty";
export interface BuildItem {
  label: string;
  value: string;
  /** A path the suite can reveal, or a plain value. */
  kind: "file" | "folder" | "value";
  /** Tool that linked it ("rfam-slicer 0.1.11"); missing = linked by hand. */
  source?: string | null;
  when?: string | null;
}
export interface BuildStep {
  step: BuildStepId;
  tool: string;
  state: BuildStepState;
  /** One line: what happened, e.g. "FGM solve, 3 levels". */
  title: string;
  when?: string | null;
  items: BuildItem[];
}
export interface Build {
  id: string;
  part: string;
  created: string;
  note?: string | null;
  /** Free-text project or campaign; "" = uncategorized. */
  category: string;
  archived: boolean;
  /** When it was deleted (only on records in Deleted builds). */
  deleted?: string | null;
  steps: BuildStep[];
}
