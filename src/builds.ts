// Builds: one row per part, one chain per build. The main screen shows only the chain; a step's
// files, versions and actions open below it on click, and the only button on the chain is the
// hand-off on the step that is next.
import type { Build, BuildStep, BuildStepId, BuildStepState } from "./types.ts";
import { iconSvg } from "./icons.ts";

export const CHAIN: { step: BuildStepId; name: string; tool: string; next?: string }[] = [
  { step: "simulate", name: "Simulate", tool: "heatr", next: "Open in Slicer" },
  { step: "slice", name: "Grade and slice", tool: "rfam-slicer", next: "Open job in Printerface" },
  { step: "print", name: "Print", tool: "vpi", next: "Set up RF sinter" },
  { step: "sinter", name: "RF sinter", tool: "tc", next: "Open in VoxelBench" },
  { step: "measure", name: "Measure", tool: "voxelbench" },
];

const esc = (s: unknown) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

const DOT: Record<BuildStepState, string> = { done: "on", running: "attn", failed: "bad", next: "off", empty: "off" };
const WORD: Record<BuildStepState, string> = { done: "Done", running: "Running", failed: "Failed", next: "Next", empty: "Not yet" };

export function stepOf(b: Build, id: BuildStepId): BuildStep {
  return b.steps.find((s) => s.step === id) ?? { step: id, tool: CHAIN.find((c) => c.step === id)!.tool, state: "empty", title: "", items: [] };
}

/** The step a hand-off starts from: the last done step whose next step hasn't started. */
export function handoffFrom(b: Build): BuildStepId | null {
  for (let i = CHAIN.length - 2; i >= 0; i--) {
    const here = stepOf(b, CHAIN[i].step).state;
    const after = stepOf(b, CHAIN[i + 1].step).state;
    if (here === "done") return after === "empty" || after === "next" ? CHAIN[i].step : null;
  }
  return null;
}

function miniDots(b: Build): string {
  return `<span class="mini">${CHAIN.map((c) => `<span class="dot ${DOT[stepOf(b, c.step).state]}"></span>`).join("")}</span>`;
}

function newForm(): string {
  return `<div class="newb"><input id="nb-part" placeholder="Part, e.g. Cube 25.4 mm, graded" spellcheck="false">
    <input id="nb-note" placeholder="Note (optional): DOE row, ink set" spellcheck="false">
    <button class="btn primary" data-bact="create">Create build</button></div>`;
}

export function renderBuilds(builds: Build[], sel: string | null, open: BuildStepId | null, creating = false): string {
  const b = builds.find((x) => x.id === sel) ?? builds[0];
  const list = builds
    .map(
      (x) => `<button class="brow ${x === b ? "sel" : ""}" data-build="${esc(x.id)}">
        <span class="brow-id mono">${esc(x.id)}</span>
        <span class="brow-part">${esc(x.part)}</span>
        <span class="brow-meta muted">${esc(x.created)}</span>${miniDots(x)}
      </button>`,
    )
    .join("");
  if (!b) {
    return `<div class="builds empty"><h1>Builds</h1><p class="muted">A build follows one part from simulation to the CT scan: each step links the run, job or recording it made, so months later you can see which code and settings made the part.</p>${newForm()}</div>`;
  }
  const from = handoffFrom(b);
  const chain = CHAIN.map((c, i) => {
    const s = stepOf(b, c.step);
    const isOpen = open === c.step;
    return `${i ? `<span class="link ${stepOf(b, CHAIN[i - 1].step).state === "done" && s.state !== "empty" ? "on" : ""}"></span>` : ""}
      <div class="node is-${s.state} ${isOpen ? "open" : ""}">
        <button class="node-b" data-bstep="${c.step}" aria-expanded="${isOpen}">
          <span class="node-ic">${iconSvg(s.tool, c.name, 40)}</span>
          <span class="node-name">${esc(c.name)}</span>
          <span class="node-st"><span class="dot ${DOT[s.state]}"></span>${esc(s.title || WORD[s.state])}</span>
        </button>
        ${from === c.step && c.next ? `<button class="btn primary node-go" data-bact="handoff" data-bstep="${c.step}">${esc(c.next)} →</button>` : ""}
      </div>`;
  }).join("");
  const detail = open ? stepDetail(b, stepOf(b, open)) : "";
  return `<div class="builds">
    <aside class="blist">
      <div class="blist-h"><h1>Builds</h1><button class="btn" data-bact="new">${creating ? "Cancel" : "New"}</button></div>
      ${creating ? newForm() : ""}
      ${list}
    </aside>
    <section class="bmain">
      <div class="bhead">
        <div><h2><span class="mono">${esc(b.id)}</span> ${esc(b.part)}</h2>${b.note ? `<p class="muted">${esc(b.note)}</p>` : ""}</div>
        <button class="btn quiet" data-bact="export">Export record</button>
      </div>
      <div class="chain">${chain}</div>
      ${detail}
    </section>
  </div>`;
}

function stepDetail(b: Build, s: BuildStep): string {
  const c = CHAIN.find((x) => x.step === s.step)!;
  const rows = s.items.length
    ? s.items
        .map(
          (it) => `<div class="bitem"><span class="bi-label">${esc(it.label)}</span>
            <span class="bi-val ${it.kind === "value" ? "" : "mono"}">${esc(it.value)}</span>
            ${it.kind === "value" ? "<span></span>" : `<button class="btn quiet" data-bact="reveal" data-path="${esc(it.value)}">Show</button>`}</div>`,
        )
        .join("")
    : `<p class="muted">Nothing linked yet. ${c.step === "simulate" ? "Send a HEATR run here, or link a run folder." : "It fills in when the previous step hands off, or link a file by hand."}</p>`;
  return `<div class="bdetail">
    <div class="bd-h"><span class="dot ${DOT[s.state]}"></span><b>${esc(c.name)}</b><span class="muted">${esc(WORD[s.state])}${s.when ? ` · ${esc(s.when)}` : ""}</span>
      <span class="bd-act">
        <button class="btn quiet" data-bact="link-file" data-bstep="${s.step}">Link file…</button>
        <button class="btn quiet" data-bact="link-folder" data-bstep="${s.step}">Link folder…</button>
        ${s.state === "running" || s.state === "failed" ? `<button class="btn quiet" data-bact="mark" data-state="done" data-bstep="${s.step}">Mark done</button>` : ""}
        ${s.state === "running" ? `<button class="btn quiet" data-bact="mark" data-state="failed" data-bstep="${s.step}">Mark failed</button>` : ""}
        <button class="btn" data-bact="open-tool" data-id="${esc(s.tool)}">Open in tool</button></span></div>
    ${rows}
  </div>`;
}
