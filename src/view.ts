// Pure helpers: what a card says and which buttons it offers. No DOM, so they are tested.
import type { RunState, ToolView, UpdateInfo } from "./types.ts";

export type Action = "open" | "open-link" | "start" | "stop" | "install" | "update" | "log";

export interface Button {
  action: Action;
  label: string;
  primary?: boolean;
  quiet?: boolean;
  disabled?: boolean;
}

export function stateLabel(t: ToolView): string {
  if (t.kind === "link") return "Web";
  if (!t.supported) return "Not for this computer";
  if (t.working) return "Working";
  if (t.kind === "page" && t.state === "not_installed") return "Comes with RFAM Slicer";
  if (t.kind === "page" && t.state === "stopped") return "Ready";
  const labels: Record<RunState, string> = {
    not_installed: "Not installed",
    stopped: "Stopped",
    starting: "Starting",
    running: "Running",
    external: "Running outside the suite",
    crashed: "Stopped unexpectedly",
  };
  return labels[t.state];
}

/** The status dot: one meaning everywhere. */
export function dotClass(t: ToolView): string {
  if (t.kind === "link") return "ext";
  if (t.working || t.state === "starting") return "attn";
  if (t.state === "running") return "on";
  if (t.state === "external") return "ext";
  if (t.state === "crashed") return "attn";
  return "off";
}

export function buttonsFor(t: ToolView, upd?: UpdateInfo): Button[] {
  if (t.kind === "link") return [{ action: "open-link", label: "Open in browser", primary: true }];
  if (!t.supported) return [];
  if (t.working) return [{ action: "log", label: "Working…", disabled: true }];
  // A page of another tool: one button. Opening it starts that tool if needed; install, update and
  // stop live on the tool it comes with.
  if (t.kind === "page") {
    if (t.state === "not_installed") return [{ action: "open", label: "Install RFAM Slicer first", disabled: true }];
    if (t.state === "starting") return [{ action: "open", label: "Starting…", disabled: true }];
    return [{ action: "open", label: "Open", primary: true }];
  }
  const b: Button[] = [];
  switch (t.state) {
    case "not_installed":
      b.push({ action: "install", label: "Install", primary: true });
      break;
    case "stopped":
      b.push({ action: "start", label: "Start", primary: true });
      break;
    case "starting":
      b.push({ action: "start", label: "Starting…", disabled: true });
      break;
    case "running":
      b.push({ action: "open", label: "Open", primary: true });
      b.push({ action: "stop", label: "Stop", quiet: true });
      break;
    case "external":
      b.push({ action: "open", label: "Open", primary: true });
      b.push({ action: "stop", label: "Stop", quiet: true });
      break;
    case "crashed":
      b.push({ action: "start", label: "Start again", primary: true });
      b.push({ action: "log", label: "Log", quiet: true });
      break;
  }
  if (upd?.newer && upd.latest && t.state !== "not_installed") {
    b.push({ action: "update", label: `Update to ${upd.latest.version}` });
  }
  return b;
}

/** Tools offered by "Update all": newer release, not pinned (HEATR updates one at a time). */
export function updateAllCandidates(tools: ToolView[], updates: Map<string, UpdateInfo>): ToolView[] {
  return tools.filter((t) => {
    const u = updates.get(t.id);
    return !!u?.newer && !t.pinned && t.supported && t.state !== "not_installed";
  });
}

export function groupBySteps(stepIds: string[], tools: ToolView[]): Map<string, ToolView[]> {
  const m = new Map<string, ToolView[]>(stepIds.map((s) => [s, []]));
  for (const t of tools) {
    if (t.hidden) continue;
    m.get(t.step)?.push(t);
  }
  return m;
}
