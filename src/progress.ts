// Progress bars for installs and updates. The suite sends ordinary log lines on "tool-progress"; a line that starts
// with \u0001 is a bar update instead: "\u0001<stage>\u0001<fraction 0..1, or - when unknown>" (install.rs
// progress_line). Each stage owns a slice of one overall bar, so it only moves forward.

export type Stage = "download" | "unpack" | "env" | "steps";
export interface Bar { stage: Stage; frac: number | null }

const MARK = "\u0001";

/** Each stage's share of the overall bar: [start, end]. Setting up Python is the slow, unmeasurable part. */
const SPAN: Record<Stage, [number, number]> = { download: [0, 0.55], unpack: [0.55, 0.65], env: [0.65, 0.95], steps: [0.95, 1] };

export const STAGE_LABEL: Record<Stage, string> = {
  download: "Downloading",
  unpack: "Unpacking",
  env: "Setting up the Python environment",
  steps: "Post-install steps",
};

export function parseBar(line: string): Bar | null {
  if (!line.startsWith(MARK)) return null;
  const [, stage, f] = line.split(MARK);
  if (!stage || !(stage in SPAN)) return null;
  const n = f === "-" ? null : Number(f);
  return { stage: stage as Stage, frac: n === null || !Number.isFinite(n) ? null : Math.min(1, Math.max(0, n)) };
}

/** Where the overall bar stands (0..1), and whether the current stage is measured. An unmeasured stage sits at its
 * start and the bar shows motion instead of a number. */
export function overall(b: Bar): { value: number; known: boolean } {
  const [a, z] = SPAN[b.stage];
  return b.frac === null ? { value: a, known: false } : { value: a + (z - a) * b.frac, known: true };
}

/** The text beside the bar: the stage, and its percent when measured. */
export function barText(b: Bar): string {
  return b.frac === null ? `${STAGE_LABEL[b.stage]}…` : `${STAGE_LABEL[b.stage]} ${Math.floor(b.frac * 100)}%`;
}

/** The suite's own update: bytes so far out of the total the updater announced (null when it didn't). */
export function bytesText(done: number, total: number | null): string {
  const mb = (n: number) => (n / 1048576).toFixed(n < 10 * 1048576 ? 1 : 0);
  return total ? `${mb(done)} of ${mb(total)} MB` : `${mb(done)} MB`;
}

/** Markup for a bar (escaped text only; no HTML from the line). */
export function barHtml(value: number, known: boolean, label: string, cls = ""): string {
  const pct = Math.round(Math.min(1, Math.max(0, value)) * 100);
  const safe = label.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
  return `<div class="pbar ${known ? "" : "busy"} ${cls}" role="progressbar" aria-valuemin="0" aria-valuemax="100" ${known ? `aria-valuenow="${pct}"` : ""} aria-label="${safe}">
    <div class="pbar-fill" style="width:${pct}%"></div></div>`;
}
