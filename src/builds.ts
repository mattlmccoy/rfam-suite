// Builds: one row per part, grouped by category, one chain per build. One build at a time is
// tracked: tools started then get its ID and link what they make (src-tauri/src/buildlink.rs).
// A step's files and actions open below the chain on click.
import type { Build, BuildStep, BuildStepId, BuildStepState } from "./types.ts";
import { iconSvg } from "./icons.ts";

export const CHAIN: { step: BuildStepId; name: string; tool: string; next?: string }[] = [
  { step: "simulate", name: "Simulate", tool: "heatr", next: "Open in Slicer" },
  { step: "slice", name: "Grade and slice", tool: "rfam-slicer", next: "Open job in Printerface" },
  { step: "print", name: "Print", tool: "vpi", next: "Set up RF sinter" },
  { step: "sinter", name: "RF sinter", tool: "tc", next: "Open in VoxelBench" },
  { step: "measure", name: "Measure", tool: "voxelbench" },
];

/** The tool that does each step, as its tile is named. */
const TOOL_NAME: Record<BuildStepId, string> = { simulate: "HEATR", slice: "RFAM Slicer", print: "Printerface", sinter: "RF generator", measure: "VoxelBench" };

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

export interface BuildsView {
  builds: Build[];
  deleted: Build[];
  sel: string | null;
  open: BuildStepId | null;
  tracked: string | null;
  cat: string;
  q: string;
  showArchived: boolean;
  showDeleted: boolean;
  menu: boolean;
  /** Inline form open: a new build, editing the selected one, or confirming its delete. */
  form: "new" | "edit" | "delete" | null;
}

const UNCAT = "Uncategorized";
const catOf = (b: Build) => b.category?.trim() || UNCAT;

/** Categories in first-seen order (newest builds first), for chips and suggestions. */
export function categories(builds: Build[]): string[] {
  return [...new Set(builds.filter((b) => !b.archived).map(catOf))];
}

/** Builds the list shows: not archived, in the chosen category, matching the search. */
export function visible(builds: Build[], cat: string, q: string): Build[] {
  const needle = q.trim().toLowerCase();
  return builds.filter(
    (b) =>
      !b.archived &&
      (cat === "All" || catOf(b) === cat) &&
      (!needle || [b.id, b.part, b.note ?? "", b.category].join(" ").toLowerCase().includes(needle)),
  );
}

function miniDots(b: Build): string {
  return `<span class="mini">${CHAIN.map((c) => `<span class="dot ${DOT[stepOf(b, c.step).state]}"></span>`).join("")}</span>`;
}

function catList(builds: Build[]): string {
  return `<datalist id="b-cats">${categories(builds).filter((c) => c !== UNCAT).map((c) => `<option value="${esc(c)}">`).join("")}</datalist>`;
}

function newForm(v: BuildsView): string {
  return `<div class="newb"><input id="nb-part" placeholder="Part, e.g. Cube 25.4 mm, graded" spellcheck="false">
    <input id="nb-cat" list="b-cats" placeholder="Category, e.g. Cube DOE" spellcheck="false">
    <input id="nb-note" placeholder="Note (optional): DOE row, ink set" spellcheck="false">
    <label class="chk"><input type="checkbox" id="nb-track" checked> Track it now</label>
    <button class="btn primary" data-bact="create">Create build</button>${catList(v.builds)}</div>`;
}

function row(b: Build, v: BuildsView, sel: Build | undefined): string {
  const tr = b.id === v.tracked;
  return `<button class="brow ${b === sel ? "sel" : ""} ${tr ? "tracked" : ""}" data-build="${esc(b.id)}">
    <span class="brow-id mono">${esc(b.id)}</span>${tr ? `<span class="btag accent">Tracking</span>` : b.archived ? `<span class="btag">Archived</span>` : miniDots(b)}
    <span class="brow-part">${esc(b.part)}</span>
    <span class="brow-meta muted">${esc(b.created)}${b.note ? ` · ${esc(b.note)}` : ""}</span>
  </button>`;
}

function list(v: BuildsView, sel: Build | undefined): string {
  const cats = categories(v.builds);
  const vis = visible(v.builds, v.cat, v.q);
  const groups = [...new Set(vis.map(catOf))];
  const arch = v.builds.filter((b) => b.archived);
  const grouped = groups
    .map((g) => {
      const rows = vis.filter((b) => catOf(b) === g);
      return `${cats.length > 1 ? `<div class="bgrp"><span>${esc(g)}</span><span>${rows.length}</span></div>` : ""}${rows.map((b) => row(b, v, sel)).join("")}`;
    })
    .join("");
  return `<aside class="blist">
    <div class="blist-h"><h1>Builds</h1><button class="btn" data-bact="new">${v.form === "new" ? "Cancel" : "New build"}</button></div>
    ${v.form === "new" ? newForm(v) : ""}
    ${v.builds.length > 4 || v.q ? `<input id="b-search" class="bsearch" type="search" placeholder="Search part, note or ID" value="${esc(v.q)}" spellcheck="false">` : ""}
    ${cats.length > 1 ? `<div class="bchips">${["All", ...cats].map((c) => `<button class="bchip" data-bcat="${esc(c)}" aria-pressed="${c === v.cat}">${esc(c)}</button>`).join("")}</div>` : ""}
    ${grouped || `<p class="muted">No builds match.</p>`}
    <div class="bfoot">
      ${arch.length ? `<button class="btn quiet" data-bact="show-archived">${v.showArchived ? "Hide" : "Show"} archived (${arch.length})</button>` : ""}
      ${v.deleted.length ? `<button class="btn quiet" data-bact="show-deleted">${v.showDeleted ? "Hide" : "Show"} deleted (${v.deleted.length})</button>` : ""}
    </div>
    ${v.showArchived ? arch.map((b) => row(b, v, sel)).join("") : ""}
    ${v.showDeleted ? v.deleted.map((b) => `<div class="brow deleted"><span class="brow-id mono">${esc(b.id)}</span><button class="btn quiet" data-bact="restore" data-id="${esc(b.id)}">Restore</button><span class="brow-part">${esc(b.part)}</span><span class="brow-meta muted">Deleted ${esc(b.deleted ?? "")}</span></div>`).join("") : ""}
  </aside>`;
}

function menu(b: Build): string {
  return `<div class="bmenu" role="menu">
    <button data-bact="edit">Rename, note or category…</button>
    <button data-bact="duplicate">Duplicate (same part, new ID)</button>
    <button data-bact="export">Export record…</button>
    <hr>
    <button data-bact="archive">${b.archived ? "Unarchive" : "Archive"}</button>
    <button class="danger" data-bact="delete">Delete…</button>
  </div>`;
}

function editForm(b: Build, v: BuildsView): string {
  return `<div class="bform">
    <label><span>Part</span><input id="be-part" value="${esc(b.part)}" spellcheck="false"></label>
    <label><span>Category</span><input id="be-cat" list="b-cats" value="${esc(b.category)}" placeholder="${UNCAT}" spellcheck="false"></label>
    <label><span>Note</span><input id="be-note" value="${esc(b.note ?? "")}" spellcheck="false"></label>
    <div class="bform-act"><button class="btn quiet" data-bact="cancel">Cancel</button><button class="btn primary" data-bact="save">Save</button></div>${catList(v.builds)}
  </div>`;
}

function deleteForm(b: Build): string {
  return `<div class="bform warn"><p><b>Delete ${esc(b.id)}?</b> The record moves to Deleted builds, where you can restore it. Linked runs, jobs and recordings stay where they are.</p>
    <div class="bform-act"><button class="btn quiet" data-bact="cancel">Cancel</button><button class="btn danger" data-bact="delete-ok">Delete</button></div></div>`;
}

export function renderBuilds(v: BuildsView): string {
  const b = v.builds.find((x) => x.id === v.sel) ?? visible(v.builds, v.cat, v.q)[0] ?? v.builds[0];
  if (!b) {
    return `<div class="builds empty"><h1>Builds</h1><p class="muted">A build follows one part from simulation to the CT scan. Track a build and the tools link the runs, jobs and recordings they make to it, so months later you can see which code and settings made the part.</p>${newForm(v)}
      ${v.deleted.length ? `<button class="btn quiet" data-bact="show-deleted">${v.showDeleted ? "Hide" : "Show"} deleted (${v.deleted.length})</button>${v.showDeleted ? v.deleted.map((d) => `<div class="brow deleted"><span class="brow-id mono">${esc(d.id)}</span><button class="btn quiet" data-bact="restore" data-id="${esc(d.id)}">Restore</button><span class="brow-part">${esc(d.part)}</span></div>`).join("") : ""}` : ""}</div>`;
  }
  const tracked = b.id === v.tracked;
  const from = handoffFrom(b);
  const chain = CHAIN.map((c, i) => {
    const s = stepOf(b, c.step);
    const isOpen = v.open === c.step;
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
  const detail = v.open ? stepDetail(b, stepOf(b, v.open), tracked) : "";
  return `<div class="builds">
    ${list(v, b)}
    <section class="bmain">
      <div class="bhead">
        <div><h2><span class="mono">${esc(b.id)}</span> ${esc(b.part)}${b.category ? ` <span class="btag">${esc(b.category)}</span>` : ""}${b.archived ? ` <span class="btag">Archived</span>` : ""}</h2>${b.note ? `<p class="muted">${esc(b.note)}</p>` : ""}</div>
        <div class="bhead-act">
          ${tracked ? `<button class="btn" data-bact="untrack">Stop tracking</button>` : b.archived ? "" : `<button class="btn primary" data-bact="track">Track this build</button>`}
          <button class="btn" data-bact="menu" aria-label="More actions for ${esc(b.id)}" aria-expanded="${v.menu}">⋯</button>
          ${v.menu ? menu(b) : ""}
        </div>
      </div>
      ${v.form === "edit" ? editForm(b, v) : v.form === "delete" ? deleteForm(b) : ""}
      ${tracked
        ? `<div class="btrack"><span class="pulse"></span><span><b>Tracking.</b> HEATR, RFAM Slicer, Printerface and FLIR studio started from now on link their runs, jobs and recordings here. A tool that was already open links after you restart it.</span></div>`
        : `<div class="btrack off"><span>Not tracked: tools won't link anything here. Press <b>Track this build</b> before you start them, or link files by hand.</span></div>`}
      <div class="chain">${chain}</div>
      ${detail}
    </section>
  </div>`;
}

function stepDetail(b: Build, s: BuildStep, tracked: boolean): string {
  const tool = TOOL_NAME[s.step];
  const rows = s.items.length
    ? s.items
        .map(
          (it, i) => `<div class="bitem"><span class="bi-label">${esc(it.label)}</span>
            <span class="bi-val ${it.kind === "value" ? "" : "mono"}" title="${esc(it.value)}">${esc(it.value)}</span>
            <span class="bi-src ${it.source ? "auto" : ""}">${it.source ? `Linked by ${esc(it.source)}` : "Linked by hand"}${it.when ? ` · ${esc(it.when)}` : ""}</span>
            <span class="bi-act">${it.kind === "value" ? "" : `<button class="btn quiet" data-bact="reveal" data-path="${esc(it.value)}">Show</button>`}<button class="btn quiet bi-rm" data-bact="unlink" data-bstep="${s.step}" data-idx="${i}" aria-label="Remove this link">×</button></span></div>`,
        )
        .join("")
    : `<p class="muted">Nothing linked yet. ${tracked ? `While this build is tracked, ${esc(tool)} links what it makes here.` : `Track this build before you start ${esc(tool)}, or link a file by hand.`}</p>`;
  return `<div class="bdetail">
    <div class="bd-h"><span class="dot ${DOT[s.state]}"></span><b>${esc(tool)}</b><span class="muted">${esc(WORD[s.state])}${s.when ? ` · ${esc(s.when)}` : ""}</span>
      <span class="bd-act">
        <button class="btn quiet" data-bact="link-file" data-bstep="${s.step}">Link file…</button>
        <button class="btn quiet" data-bact="link-folder" data-bstep="${s.step}">Link folder…</button>
        ${s.state === "running" || s.state === "failed" ? `<button class="btn quiet" data-bact="mark" data-state="done" data-bstep="${s.step}">Mark done</button>` : ""}
        ${s.state === "running" ? `<button class="btn quiet" data-bact="mark" data-state="failed" data-bstep="${s.step}">Mark failed</button>` : ""}
        ${s.state !== "empty" ? `<button class="btn quiet" data-bact="mark" data-state="empty" data-bstep="${s.step}">Reset step</button>` : ""}
        <button class="btn" data-bact="open-tool" data-id="${esc(s.tool)}">Open in tool</button></span></div>
    ${rows}
  </div>`;
}
