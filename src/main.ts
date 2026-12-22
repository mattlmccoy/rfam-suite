import { listen } from "@tauri-apps/api/event";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl, openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import { ask, open as pickPath } from "@tauri-apps/plugin-dialog";
import { check as checkSuiteUpdate, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api } from "./api.ts";
import type { Build, BuildStepId, Check, CheckStatus, HealthNow, Overview, ToolView, UpdateInfo } from "./types.ts";
import { iconSvg } from "./icons.ts";
import { renderBuilds, type BuildsView } from "./builds.ts";
import { renderChangelog } from "./changelog.ts";
import { renderLive } from "./health.ts";
import { mountPhone } from "./phone.ts";
import { barHtml, barText, bytesText, overall, parseBar, type Bar } from "./progress.ts";
import { updateErrorLines } from "./update_errors.ts";
import { buttonsFor, dotClass, groupBySteps, stateLabel, updateAllCandidates, type Action } from "./view.ts";

const $ = <T extends HTMLElement>(sel: string) => document.querySelector(sel) as T;
const esc = (s: unknown) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

let ov: Overview | null = null;
let updates = new Map<string, UpdateInfo>();
let suiteUpdate: Update | null = null;
let installFix: string | null = null; // set when macOS runs the app from a temporary copy
let selected: string | null = null; // the tool shown under the row
const progress = new Map<string, string>(); // last install line per tool
const bars = new Map<string, Bar>(); // last progress-bar update per tool (install / update)

/** The install bar for a tool, or "" when none is running. */
function toolBar(id: string, cls: string, withText: boolean): string {
  const b = bars.get(id);
  if (!b) return "";
  const o = overall(b);
  return barHtml(o.value, o.known, barText(b), cls) + (withText ? `<p class="pbar-t mono">${esc(barText(b))}</p>` : "");
}
let tab: "tools" | "builds" | "phone" | "health" | "settings" = "tools";
let builds: Build[] = [];
let selBuild: string | null = null;
let openStep: BuildStepId | null = null;
let buildsDeleted: Build[] = [];
let trackedBuild: string | null = null;
let buildCat = "All";
let buildQ = "";
let buildShowArchived = false;
let buildShowDeleted = false;
let buildMenu = false;
let buildForm: BuildsView["form"] = null;
let health: Check[] | null = null; // last "Check computer" result
let healthAt = "";
let healthRunning = false;
let live: HealthNow | null = null; // the health monitor's last look, every 30 s
let historyOpen = false;
const logsOpen = new Set<string>(); // log panels kept open across refreshes
let editing = false; // unsaved typing in a details panel: don't redraw over it

let toastUndo: (() => Promise<void>) | null = null;
function toast(msg: string, ms = 6000, undo?: () => Promise<void>) {
  const t = $("#toast");
  t.textContent = msg;
  toastUndo = undo ?? null;
  if (undo) {
    const b = document.createElement("button");
    b.className = "toast-undo";
    b.textContent = "Undo";
    b.onclick = async () => {
      const u = toastUndo;
      toastUndo = null;
      t.hidden = true;
      if (u) await u().catch((e) => toast(String(e), 9000));
    };
    t.append(" ", b);
  }
  t.hidden = false;
  clearTimeout((toast as any).h);
  (toast as any).h = setTimeout(() => (t.hidden = true), ms);
}

async function refresh() {
  ov = await api.overview();
  render();
}

// ------------------------------------------------------------------------------- rendering

function render() {
  if (!ov) return;
  $("#tools-tab").hidden = tab !== "tools";
  $("#settings-tab").hidden = tab !== "settings";
  $("#health-tab").hidden = tab !== "health";
  $("#builds-tab").hidden = tab !== "builds";
  $("#phone-tab").hidden = tab !== "phone";
  document.querySelectorAll<HTMLButtonElement>(".tab").forEach((b) =>
    b.setAttribute("aria-selected", String(b.dataset.tab === tab)),
  );
  renderUpdates();
  renderRunning();
  if (tab === "tools" && !editing) {
    renderTools();
    for (const id of logsOpen) fillLog(id);
  }
}

function renderUpdates() {
  const el = $("#updates");
  if (!ov) return;
  const cands = updateAllCandidates(ov.tools, updates);
  const pinned = ov.tools.filter((t) => t.pinned && updates.get(t.id)?.newer);
  const parts: string[] = [];
  if (installFix) {
    parts.push(`<div class="upd-row"><span><b>Finish installing RFAM Suite.</b> macOS is running it from a temporary copy, so it can't update itself yet.</span>
      <button class="btn primary" data-finish-install>Finish and reopen</button></div>`);
  }
  if (suiteUpdate) {
    parts.push(`<div class="upd-row"><span><b>RFAM Suite ${esc(suiteUpdate.version)}</b> is available.</span>
      <button class="btn primary" data-suite-update>Update the suite and restart</button></div>`);
  }
  if (cands.length) {
    const list = cands.map((t) => `${esc(t.name)} <span class="mono">${esc(t.current)} → ${esc(updates.get(t.id)!.latest!.version)}</span>`).join(", ");
    parts.push(`<div class="upd-row"><span>${list}</span><button class="btn primary" data-update-all>Update ${cands.length === 1 ? "" : "all "}(${cands.length})</button></div>`);
  }
  for (const t of pinned) {
    parts.push(`<div class="upd-row"><span>${esc(t.name)} <span class="mono">${esc(t.current)} → ${esc(updates.get(t.id)!.latest!.version)}</span>
      <span class="muted">is pinned: it updates only from its own card, so results never change by surprise.</span></span></div>`);
  }
  const errs = [...updates.values()]
    .filter((u) => u.error)
    .map((u) => ({ name: ov?.tools.find((t) => t.id === u.id)?.name ?? u.id, error: u.error! }));
  for (const line of updateErrorLines(errs)) parts.push(`<div class="upd-row muted">${esc(line)}</div>`);
  el.innerHTML = parts.join("");
  el.hidden = parts.length === 0;
}

let rig: { id: string; name: string; busy: string[] }[] = [];

/** The rig strip: each running instrument and what it is doing, only while something runs. */
function renderRunning() {
  const el = $("#running");
  el.hidden = tab !== "tools" || rig.length === 0;
  el.innerHTML = rig
    .map(
      (r) => `<span class="rig"><span class="dot ${r.busy.length ? "attn" : "on"}"></span><b>${esc(SHORT[r.id] ?? r.name)}</b>
        <span class="muted">${esc(r.busy.length ? r.busy.join(", ") : "idle")}</span></span>`,
    )
    .join("");
}

/** One app tile in the process row: icon, name, state, one main action. */
function tile(t: ToolView): string {
  const u = updates.get(t.id);
  const main = buttonsFor(t, u).find((b) => b.primary || b.disabled);
  const hasUpdate = !!(u?.newer && t.state !== "not_installed");
  const label = t.kind === "link" ? "Web app" : t.state === "external" ? "Running outside suite" : stateLabel(t);
  const prog = t.working ? progress.get(t.id) : null;
  return `<div class="app ${selected === t.id ? "sel" : ""} ${t.state === "running" ? "live" : ""}" data-sel="${t.id}" role="button" tabindex="0" aria-pressed="${selected === t.id}">
    <span class="app-ic">${iconSvg(t.id, t.name, 76)}${hasUpdate ? `<span class="badge" title="Update available">↑</span>` : ""}</span>
    <span class="app-name">${esc(SHORT[t.id] ?? t.name)}</span>
    <span class="app-st"><span class="dot ${dotClass(t)}"></span>${esc(prog ?? label)}</span>
    ${t.working ? toolBar(t.id, "tile", false) : ""}
    ${t.kind === "operator" && (t.state === "running" || t.state === "external") && !t.working ? `<button class="app-stop" data-act="stop" data-id="${t.id}" title="Stop ${esc(t.name)}" aria-label="Stop ${esc(t.name)}"><svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true"><rect x="2" y="2" width="8" height="8" rx="1.5" fill="currentColor"/></svg></button>` : ""}
    ${main ? `<button class="btn ${main.primary ? "primary" : ""} app-go" data-act="${main.action}" data-id="${t.id}" ${main.disabled ? "disabled" : ""}>${esc(launchLabel(main.label))}</button>` : `<span class="app-go muted">Not for this computer</span>`}
  </div>`;
}

/** Tile names short enough for one line; the panel shows the full name. */
const SHORT: Record<string, string> = { rip: "RIP (PDF)", tc: "RF generator", ids: "Ink (IDS)", nanovna: "NanoVNA", voxelbench: "VoxelBench" };

const launchLabel = (l: string) => (l === "Open" || l === "Start" ? "Launch" : l === "Open in browser" ? "Launch" : l);

/** The selected tool, under the row: everything that is not the main action. */
function panel(t: ToolView): string {
  const u = updates.get(t.id);
  const btns = buttonsFor(t, u)
    .map((b) => `<button class="btn ${b.primary ? "primary" : ""} ${b.quiet ? "quiet" : ""} ${b.action === "update" ? "accent" : ""}"
      data-act="${b.action}" data-id="${t.id}" ${b.disabled ? "disabled" : ""}>${esc(launchLabel(b.label))}</button>`)
    .join("");
  const version = t.kind === "link" ? "Web app" : t.kind === "page" ? (t.current ? `Part of RFAM Slicer ${t.current}` : "Comes with RFAM Slicer") : t.current ? `Version ${t.current}` : "Not installed";
  const prog = progress.get(t.id);
  return `<section class="panel">
    <div class="panel-h">
      ${iconSvg(t.id, t.name, 56)}
      <div class="panel-t"><h2>${esc(t.name)}</h2>
        <p>${esc(t.summary)}</p>
        <p class="muted mono">${esc(version)}${t.pinned ? " · pinned, updates only when you choose" : ""}${t.port ? ` · 127.0.0.1:${t.port}` : ""}</p></div>
      <div class="panel-b">${btns}</div>
    </div>
    ${t.note ? `<p class="note">${esc(t.note)}</p>` : ""}
    ${t.state === "crashed" && t.crash ? `<pre class="crash">${esc(t.crash)}</pre>` : ""}
    ${t.working ? toolBar(t.id, "panel", true) : ""}
    ${t.working && prog ? `<p class="prog mono">${esc(prog)}</p>` : ""}
    ${t.kind === "operator" && t.supported ? details(t) : ""}
  </section>`;
}

function details(t: ToolView): string {
  const settings = t.settings
    .map((s) => `<label class="field"><span>${esc(s.label)}${s.help ? `<small>${esc(s.help)}</small>` : ""}</span>
      <span class="row"><input data-setting="${esc(s.key)}" data-id="${t.id}" value="${esc(s.value)}" placeholder="${esc(s.default ?? "")}" spellcheck="false">
      ${s.kind !== "text" ? `<button class="btn quiet" data-pick="${s.kind}" data-for="${esc(s.key)}" data-id="${t.id}">Choose…</button>` : ""}</span></label>`)
    .join("");
  return `<div class="details">
    <dl>
      <dt>Version</dt><dd class="mono">${esc(t.current ?? "none")}${t.previous ? ` <button class="btn quiet" data-act2="rollback" data-id="${t.id}">Go back to ${esc(t.previous)}</button>` : ""}
        <button class="btn quiet" data-act2="versions" data-id="${t.id}">Other versions…</button>
        <button class="btn quiet" data-act2="changelog" data-id="${t.id}">Changelog</button></dd>
      <dt>Source</dt><dd class="mono">${esc(t.source)}</dd>
      ${t.port ? `<dt>Address</dt><dd class="mono">http://127.0.0.1:${t.port} <button class="btn quiet" data-act2="browser" data-id="${t.id}">Open in browser</button></dd>` : ""}
      <dt>Data folder</dt><dd class="mono">${esc(t.data_dir)} <button class="btn quiet" data-act2="reveal" data-path="${esc(t.data_dir)}">Show</button></dd>
    </dl>
    <div class="versions" id="versions-${t.id}"></div>
    ${settings}
    <label class="field"><span>Data folder<small>Results and recordings. Point it at existing data on computers that already have runs.</small></span>
      <span class="row"><input data-toolfield="data_dir" data-id="${t.id}" value="${esc(t.data_dir)}" spellcheck="false">
      <button class="btn quiet" data-pick="folder" data-for="@data_dir" data-id="${t.id}">Choose…</button></span></label>
    <label class="field"><span>Run from a local checkout<small>For development: runs this folder instead of the installed version. Leave empty normally.</small></span>
      <span class="row"><input data-toolfield="dev_path" data-id="${t.id}" value="${esc(t.dev_path ?? "")}" spellcheck="false">
      <button class="btn quiet" data-pick="folder" data-for="@dev_path" data-id="${t.id}">Choose…</button></span></label>
    <div class="tool-f">
      <button class="btn" data-act2="save" data-id="${t.id}">Save settings</button>
      ${t.has_prereqs ? `<button class="btn quiet" data-act2="prereqs" data-id="${t.id}">Check prerequisites</button>` : ""}
      <button class="btn quiet" data-act2="log" data-id="${t.id}">Log</button>
      ${t.state === "running" ? `<button class="btn quiet" data-act2="force-stop" data-id="${t.id}">Force stop</button>` : ""}
      <button class="btn quiet" data-act2="hide" data-id="${t.id}">Hide on this computer</button>
    </div>
    <pre class="log" id="log-${t.id}" hidden></pre>
  </div>`;
}

function renderTools() {
  const groups = groupBySteps(ov!.steps.map((s) => s.id), ov!.tools);
  const visible = ov!.tools.filter((t) => !t.hidden);
  if (!selected || !visible.some((t) => t.id === selected)) selected = visible[0]?.id ?? null;
  const hidden = ov!.tools.filter((t) => t.hidden);
  const process = ov!.steps.filter((s) => s.id !== "bench" && (groups.get(s.id) ?? []).length);
  const bench = groups.get("bench") ?? [];
  const sel = visible.find((t) => t.id === selected);
  $("#tools-tab").innerHTML =
    `<div class="process" role="list">` +
    process
      .map((s, i) => `<div class="stage" role="listitem">
        <div class="stage-h"><span class="stage-n mono">${i + 1}</span>${esc(s.name)}</div>
        <div class="stage-apps">${groups.get(s.id)!.map(tile).join("")}</div></div>`)
      .join(`<div class="arrow" aria-hidden="true"></div>`) +
    (bench.length
      ? `<div class="stage bench" role="listitem"><div class="stage-h">Bench</div><div class="stage-apps">${bench.map(tile).join("")}</div></div>`
      : "") +
    `</div>` +
    (sel ? panel(sel) : "") +
    (hidden.length
      ? `<p class="muted hiddenlist">Hidden here: ${hidden.map((t) => `<button class="btn quiet" data-act2="unhide" data-id="${t.id}">${esc(t.name)}</button>`).join(" ")}</p>`
      : "");
}

// ------------------------------------------------------------------------------ appearance

type Theme = "system" | "light" | "dark";
const darkQuery = matchMedia("(prefers-color-scheme: dark)");
function themeSetting(): Theme {
  const t = localStorage.getItem("rfam-theme");
  return t === "light" || t === "dark" ? t : "system";
}
function applyTheme() {
  const t = themeSetting();
  const light = t === "light" || (t === "system" && !darkQuery.matches);
  document.documentElement.dataset.theme = light ? "light" : "dark";
}
darkQuery.addEventListener("change", applyTheme);
applyTheme();

// ------------------------------------------------------------------------- builds

async function loadBuilds() {
  [builds, buildsDeleted, trackedBuild] = await Promise.all([
    api.builds().catch(() => []),
    api.deletedBuilds().catch(() => []),
    api.currentBuild().catch(() => null),
  ]);
  drawBuilds();
  drawTrackPill();
}

/** The tracked build, on every tab: the one sign that tools are linking their work somewhere. */
function drawTrackPill() {
  const el = $("#track-pill");
  const b = builds.find((x) => x.id === trackedBuild);
  el.hidden = !b;
  if (!b) return;
  el.innerHTML = `<button class="track-go" data-tab="builds" data-track-go="1" title="Tools started now link their runs, jobs and recordings to this build"><span class="pulse"></span>Tracking <b class="mono">${esc(b.id)}</b> <span class="track-part">${esc(b.part)}</span></button><button class="track-x" data-bact="untrack" aria-label="Stop tracking ${esc(b.id)}">×</button>`;
}

/** The tool each step opens, and the step that follows it. */
const STEP_TOOL: Record<BuildStepId, string> = { simulate: "heatr", slice: "rfam-slicer", print: "vpi", sinter: "tc", measure: "voxelbench" };
const NEXT: Partial<Record<BuildStepId, BuildStepId>> = { simulate: "slice", slice: "print", print: "sinter", sinter: "measure" };

async function buildAction(el: HTMLElement) {
  const b = builds.find((x) => x.id === selBuild) ?? builds[0];
  const step = el.dataset.bstep as BuildStepId | undefined;
  const save = (nb: Build) => {
    builds = builds.map((x) => (x.id === nb.id ? nb : x));
    drawBuilds();
  };
  const val = (id: string) => document.querySelector<HTMLInputElement>(id)?.value ?? "";
  const track = async (id: string | null) => {
    await api.setCurrentBuild(id);
    trackedBuild = id;
    drawBuilds();
    drawTrackPill();
  };
  if (el.dataset.bact !== "menu") buildMenu = false;
  try {
    switch (el.dataset.bact) {
      case "new": {
        buildForm = buildForm === "new" ? null : "new";
        drawBuilds();
        document.querySelector<HTMLInputElement>("#nb-part")?.focus();
        return;
      }
      case "create": {
        const nb = await api.createBuild(val("#nb-part"), val("#nb-note"), val("#nb-cat"));
        const doTrack = document.querySelector<HTMLInputElement>("#nb-track")?.checked;
        builds = [nb, ...builds];
        selBuild = nb.id;
        openStep = "simulate";
        buildForm = null;
        if (doTrack) await track(nb.id);
        drawBuilds();
        toast(doTrack ? `Created and tracking ${nb.id}. Tools you start now link their work to it.` : `Created ${nb.id}.`);
        return;
      }
      case "track": {
        const was = trackedBuild;
        await track(b.id);
        const running = ov?.tools.filter((t) => t.state === "running" && ["heatr", "rfam-slicer", "vpi", "flir"].includes(t.id)).map((t) => t.name) ?? [];
        toast(
          running.length
            ? `Tracking ${b.id}. Restart ${running.join(", ")} so ${running.length === 1 ? "it links" : "they link"} to it; they were started before.`
            : `Tracking ${b.id}. Tools you start now link their work to it.`,
          9000,
          () => track(was),
        );
        return;
      }
      case "untrack": {
        const was = trackedBuild;
        await track(null);
        toast(`Stopped tracking ${was}.`, 6000, () => track(was));
        return;
      }
      case "menu":
        buildMenu = !buildMenu;
        drawBuilds();
        return;
      case "edit":
      case "delete":
        buildForm = el.dataset.bact;
        drawBuilds();
        document.querySelector<HTMLInputElement>("#be-part")?.focus();
        return;
      case "cancel":
        buildForm = null;
        drawBuilds();
        return;
      case "save": {
        buildForm = null;
        save(await api.editBuild(b.id, val("#be-part"), val("#be-note"), val("#be-cat")));
        return;
      }
      case "duplicate": {
        const nb = await api.duplicateBuild(b.id);
        builds = [nb, ...builds];
        selBuild = nb.id;
        drawBuilds();
        toast(`Made ${nb.id}: same part, note and category, nothing linked yet.`);
        return;
      }
      case "archive": {
        const to = !b.archived;
        save(await api.archiveBuild(b.id, to));
        if (to && trackedBuild === b.id) { trackedBuild = null; drawTrackPill(); }
        toast(to ? `Archived ${b.id}. It's under "Show archived".` : `Unarchived ${b.id}.`, 6000, async () => save(await api.archiveBuild(b.id, !to)));
        return;
      }
      case "delete-ok": {
        await api.deleteBuild(b.id);
        buildForm = null;
        if (trackedBuild === b.id) trackedBuild = null;
        selBuild = null;
        await loadBuilds();
        toast(`Deleted ${b.id}. It's in Deleted builds.`, 9000, async () => { await api.restoreBuild(b.id); selBuild = b.id; await loadBuilds(); });
        return;
      }
      case "restore": {
        const id = el.dataset.id!;
        await api.restoreBuild(id);
        selBuild = id;
        await loadBuilds();
        toast(`Restored ${id}.`);
        return;
      }
      case "show-archived":
        buildShowArchived = !buildShowArchived;
        drawBuilds();
        return;
      case "show-deleted":
        buildShowDeleted = !buildShowDeleted;
        drawBuilds();
        return;
      case "unlink": {
        if (!step) return;
        const i = Number(el.dataset.idx);
        const it = b.steps.find((s) => s.step === step)?.items[i];
        save(await api.unlinkBuildItem(b.id, step, i));
        if (it && it.kind !== "value") toast(`Removed the link to ${it.value.split(/[\\/]/).filter(Boolean).pop()}. The file itself is untouched.`, 6000, async () => save(await api.linkBuildItem(b.id, step, it.label, it.value)));
        return;
      }
      case "link-file":
      case "link-folder": {
        const p = await pickPath({ directory: el.dataset.bact === "link-folder", title: `Link to ${b.id}: pick the run, job or recording` });
        if (typeof p !== "string" || !step) return;
        save(await api.linkBuildItem(b.id, step, "", p));
        return;
      }
      case "mark": {
        if (!step) return;
        if (el.dataset.state === "empty" && !confirmReset(b, step)) return;
        save(await api.setBuildStep(b.id, step, el.dataset.state!, el.dataset.state === "done" ? "Done" : ""));
        return;
      }
      case "reveal":
        await revealItemInDir(el.dataset.path!);
        return;
      case "open-tool":
        await act("open", el.dataset.id!);
        return;
      case "handoff": {
        // Open the next tool with the previous step's last linked file or folder. RFAM Slicer and
        // the Printer open it themselves (?open=); for the others, and as a backup, the path is copied.
        if (!step || !NEXT[step]) return;
        const next = NEXT[step]!;
        const from = b.steps.find((s) => s.step === step);
        const last = [...(from?.items ?? [])].reverse().find((i) => i.kind !== "value");
        if (last) await navigator.clipboard.writeText(last.value).catch(() => {});
        save(await api.setBuildStep(b.id, next, "running", `From ${b.id}`));
        openStep = next;
        drawBuilds();
        const tool = ov?.tools.find((t) => t.id === STEP_TOOL[next]);
        if (!tool) return;
        const name = last ? last.value.split(/[\\/]/).filter(Boolean).pop() : "";
        if (last && tool.kind !== "link") {
          if (tool.state === "not_installed") { toast(`Install ${tool.name} first (Apps tab).`, 9000); return; }
          if (tool.state === "stopped" || tool.state === "crashed") await api.start(tool.id);   // waits until it answers
          const how = await api.handOff(tool.id, last.value);
          toast(how === "opened" ? `Opened ${name} in ${tool.name}.` : `Opened ${tool.name}. The path is copied: paste it into the tool's Open box.`, 9000);
          return;
        }
        await act(tool.kind === "link" ? "open-link" : tool.state === "running" ? "open" : "start", tool.id);
        toast(last ? `Opened ${tool.name}. The path is copied: paste it into the tool's Open box.` : `Opened ${tool.name}.`, 9000);
        return;
      }
      case "export": {
        const d = await pickPath({ directory: true, title: `Choose where to save the ${b.id} record` });
        if (typeof d !== "string") return;
        toast(`Saved ${await api.exportBuild(b.id, d)} and a .md summary next to it.`, 9000);
        return;
      }
    }
  } catch (e) {
    toast(String(e), 12000);
  }
}

/** Reset forgets a step's links: a second click within 4 s confirms when it has any. */
let resetArmed = "";
function confirmReset(b: Build, step: string): boolean {
  const n = b.steps.find((s) => s.step === step)?.items.length ?? 0;
  const key = `${b.id}/${step}`;
  if (!n || resetArmed === key) { resetArmed = ""; return true; }
  resetArmed = key;
  setTimeout(() => { if (resetArmed === key) resetArmed = ""; }, 4000);
  toast(`Reset forgets ${n} link${n === 1 ? "" : "s"} on this step (the files stay). Click Reset step again to confirm.`, 4000);
  return false;
}

function drawBuilds() {
  const searching = document.activeElement?.id === "b-search";
  const caret = searching ? (document.activeElement as HTMLInputElement).selectionStart : null;
  $("#builds-tab").innerHTML = renderBuilds({
    builds, deleted: buildsDeleted, sel: selBuild, open: openStep, tracked: trackedBuild,
    cat: buildCat, q: buildQ, showArchived: buildShowArchived, showDeleted: buildShowDeleted, menu: buildMenu, form: buildForm,
  });
  if (searching) {
    const i = document.querySelector<HTMLInputElement>("#b-search");
    i?.focus();
    if (i && caret !== null) i.setSelectionRange(caret, caret);
  }
}

// ------------------------------------------------------------------------- check computer

const STATUS: Record<CheckStatus, { dot: string; word: string }> = {
  fail: { dot: "bad", word: "Problem" },
  warn: { dot: "attn", word: "Look" },
  unknown: { dot: "off", word: "Unknown" },
  ok: { dot: "on", word: "OK" },
};

function drawLive() {
  const el = document.querySelector("#health-live");
  if (!el) return;
  const scroll = el.querySelector(".hscroll")?.scrollTop ?? 0;
  el.innerHTML = renderLive(live, historyOpen);
  const list = el.querySelector(".hscroll");
  if (list) list.scrollTop = scroll;
  el.querySelector<HTMLDetailsElement>("[data-hhistory]")?.addEventListener("toggle", (e) => (historyOpen = (e.target as HTMLDetailsElement).open));
}

async function runHealth() {
  if (healthRunning) return;
  healthRunning = true;
  renderHealth();
  try {
    health = await api.checkComputer();
    healthAt = new Date().toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  } catch (e) {
    toast(`The check didn't run: ${e}`, 12000);
  } finally {
    healthRunning = false;
    renderHealth();
  }
}

function healthReport(): string {
  if (!health) return "";
  const lines = [`RFAM Suite check, ${new Date().toISOString()}`];
  let group = "";
  for (const c of health) {
    if (c.group !== group) lines.push("", `## ${(group = c.group)}`);
    lines.push(`[${STATUS[c.status].word}] ${c.label}: ${c.detail}${c.fix ? `  -> ${c.fix}` : ""}`);
  }
  return lines.join("\n");
}

function renderHealth() {
  const el = $("#health-tab");
  const counts = { fail: 0, warn: 0, unknown: 0, ok: 0 } as Record<CheckStatus, number>;
  for (const c of health ?? []) counts[c.status]++;
  const summary = !health
    ? "Checks the tools, their Python environments, GitHub access and the token's expiry, ports, disk space and the browser."
    : counts.fail + counts.warn + counts.unknown === 0
      ? `Everything checked out (${health.length} checks, ${esc(healthAt)}).`
      : [
          counts.fail && `${counts.fail} problem${counts.fail > 1 ? "s" : ""}`,
          counts.warn && `${counts.warn} to look at`,
          counts.unknown && `${counts.unknown} unknown`,
        ]
          .filter(Boolean)
          .join(" · ") + ` (${esc(healthAt)})`;
  const groups: [string, Check[]][] = [];
  for (const c of health ?? []) {
    const g = groups.find(([n]) => n === c.group);
    g ? g[1].push(c) : groups.push([c.group, [c]]);
  }
  const worst = (cs: Check[]) => (["fail", "warn", "unknown", "ok"] as CheckStatus[]).find((s) => cs.some((c) => c.status === s))!;
  el.innerHTML = `<div class="health">
    <div class="health-h">
      <div><h1>Health</h1><p class="muted">Looks at every running program every 30 seconds. It only reads; it never stops or restarts anything. Problems also go to this computer's notifications and phone alerts.</p></div>
    </div>
    <div id="health-live" class="health"></div>
    <div class="health-h">
      <div><h2>Check this computer</h2><p class="muted">${summary}</p></div>
      <div class="row">
        ${health ? `<button class="btn quiet" data-health="copy">Copy report</button>` : ""}
        <button class="btn quiet" data-health="diag" title="Logs, versions, settings and this check in one zip, with tokens removed">Save diagnostics…</button>
        <button class="btn primary" data-health="run" ${healthRunning ? "disabled" : ""}>${healthRunning ? "Checking…" : health ? "Check again" : "Check"}</button>
      </div>
    </div>
    ${groups
      .map(([name, cs]) => {
        const w = worst(cs);
        // A tool whose every line is OK folds to one line, so problems stand out.
        const fold = w === "ok" && cs.length > 1;
        return `<details class="hgroup" ${fold ? "" : "open"}>
          <summary><span class="dot ${STATUS[w].dot}"></span><span class="hg-name">${esc(name)}</span>
            <span class="muted">${fold ? `${cs.length} checks OK` : ""}</span></summary>
          ${cs
            .map(
              (c) => `<div class="hrow ${c.status}">
                <span class="dot ${STATUS[c.status].dot}" title="${STATUS[c.status].word}"></span>
                <span class="hr-label">${esc(c.label)}</span>
                <span class="hr-detail">${esc(c.detail)}${c.fix ? `<span class="hr-fix">${esc(c.fix)}</span>` : ""}</span>
              </div>`,
            )
            .join("")}
        </details>`;
      })
      .join("")}
  </div>`;
  drawLive();
}

async function renderSettings() {
  const s = await api.suiteSettings();
  const th = themeSetting();
  $("#settings-tab").innerHTML = `<div class="settings">
    <h1>Settings</h1>
    <fieldset class="field"><span>Appearance<small>Changes right away.</small></span>
      <span class="seg" role="radiogroup">${(["system", "light", "dark"] as Theme[])
        .map((v) => `<label><input type="radio" name="theme" value="${v}" ${th === v ? "checked" : ""}><span>${v === "system" ? "Match system" : v[0].toUpperCase() + v.slice(1)}</span></label>`)
        .join("")}</span>
    </fieldset>
    <label class="field"><span>Dropbox release folder<small>Optional. Only for tools published to a shared Dropbox folder instead of GitHub.</small></span>
      <span class="row"><input id="dropbox" value="${esc(s.dropbox_release_dir ?? "")}" spellcheck="false"><button class="btn quiet" id="pick-dropbox">Choose…</button></span></label>
    <div class="field"><span>Private tools<small>HEATR and the RFAM Slicer come from private repositories. ${
      s.lab_key_path
        ? `Using the lab key <span class="mono">${esc(s.lab_key_path)}</span>.`
        : s.github_token_set
          ? "Using a token typed in on this computer. To give other lab computers access, click <b>Save a lab key for the lab…</b> and choose a folder in the lab's shared Dropbox, at most 4 folders inside it. The suite writes <span class=\"mono\">RFAM Suite lab key.json</span> there for you; don't make the file by hand."
          : "No access yet: the suite looks for the lab key (<span class=\"mono\">RFAM Suite lab key.json</span>) in the lab's shared Dropbox folder when it starts. If it isn't found, pick it here."
    }</small></span>
      <span class="row"><button class="btn" id="use-labkey">Use lab key file…</button>${
        s.github_token_set ? `<button class="btn quiet" id="make-labkey">Save a lab key for the lab…</button>` : ""
      }</span></div>
    <label class="field"><span>Or paste a GitHub token<small>A fine-grained token with Contents: Read-only on heatr and rfam-slicer. ${s.github_token_set ? "A token is saved." : "None saved."}</small></span>
      <span class="row"><input id="token" type="password" placeholder="${s.github_token_set ? "•••••••• (leave empty to keep)" : "github_pat_…"}" autocomplete="off"></span></label>
    <label class="radio"><input type="checkbox" id="stop-on-close" ${s.stop_on_close ? "checked" : ""}> Stop a tool when its window is closed <small>After 15 seconds, and never while it is printing, recording, sintering or running a job.</small></label>
    <fieldset class="field"><span>Open tools in<small>${
      s.browser_found
        ? `Found ${esc(s.browser_found)} <span class="mono">${esc(s.browser_found_path)}</span>.`
        : "No Chrome or Edge found on this computer: tools open in the suite's own window until one is installed."
    }</small></span>
      <label class="radio"><input type="radio" name="wmode" value="chrome" ${s.window_mode === "chrome" ? "checked" : ""}> Chrome app windows <small>Recommended. Each tool gets its own window on Chrome's engine, with Web Serial for the USB tools. Uses a separate profile, not your everyday browsing.</small></label>
      <label class="radio"><input type="radio" name="wmode" value="suite" ${s.window_mode === "suite" ? "checked" : ""}> Suite windows <small>The system web engine (Safari's on the Mac, Edge's on Windows).</small></label>
      <label class="radio"><input type="radio" name="wmode" value="browser" ${s.window_mode === "browser" ? "checked" : ""}> A tab in my default browser</label>
    </fieldset>
    <label class="field"><span>Browser to use<small>Optional. A Chrome, Edge, Chromium or Brave program, if the one found isn't the one you want.</small></span>
      <span class="row"><input id="browser" value="${esc(s.browser_path ?? "")}" placeholder="${esc(s.browser_found_path ?? "")}" spellcheck="false"><button class="btn quiet" id="pick-browser">Choose…</button></span></label>
    <div class="tool-f"><button class="btn primary" id="save-suite">Save</button></div>
    <p class="muted">Everything the suite installs lives in <span class="mono">${esc(ov?.home)}</span>. Each tool keeps its previous version for one-click rollback.</p>
  </div>`;
  document.querySelectorAll<HTMLInputElement>('input[name="theme"]').forEach((r) =>
    r.addEventListener("change", () => {
      localStorage.setItem("rfam-theme", r.value);
      applyTheme();
    }),
  );
  $("#use-labkey").onclick = async () => {
    const p = await pickPath({
      directory: false,
      title: "Choose the file named \"RFAM Suite lab key.json\"",
      filters: [{ name: "RFAM Suite lab key", extensions: ["json"] }],
    });
    if (typeof p !== "string") return;
    try {
      await api.useLabKey(p);
      toast("Lab key added. Check for updates to see HEATR and the RFAM Slicer.");
    } catch (e) {
      toast(String(e), 12000);
    }
    renderSettings();
  };
  const mk = document.querySelector<HTMLButtonElement>("#make-labkey");
  if (mk)
    mk.onclick = async () => {
      const d = await pickPath({
        directory: true,
        title: "Choose a lab-shared Dropbox folder: the suite writes \"RFAM Suite lab key.json\" into it",
      });
      if (typeof d !== "string") return;
      try {
        const f = await api.makeLabKey(d);
        toast(`Saved ${f}. Lab computers that have this Dropbox folder pick it up on their next start. Keep it inside the lab's shared folder.`, 15000);
      } catch (e) {
        toast(String(e), 12000);
      }
    };
  $("#pick-dropbox").onclick = async () => {
    const p = await pickPath({ directory: true });
    if (typeof p === "string") ($("#dropbox") as HTMLInputElement).value = p;
  };
  $("#pick-browser").onclick = async () => {
    const p = await pickPath({ directory: false });
    if (typeof p === "string") ($("#browser") as HTMLInputElement).value = p;
  };
  $("#save-suite").onclick = async () => {
    const token = ($("#token") as HTMLInputElement).value;
    const mode = document.querySelector<HTMLInputElement>('input[name="wmode"]:checked')?.value ?? "chrome";
    await api.saveSuiteSettings(
      token ? token : null,
      ($("#dropbox") as HTMLInputElement).value || null,
      mode,
      ($("#browser") as HTMLInputElement).value || null,
      ($("#stop-on-close") as HTMLInputElement).checked,
    );
    toast("Saved");
    renderSettings();
  };
}

// ------------------------------------------------------------------------------- actions

async function guarded(id: string, fn: () => Promise<unknown>, done?: string) {
  try {
    await fn();
    if (done) toast(done);
  } catch (e) {
    toast(String(e), 12000);
  } finally {
    progress.delete(id);
    bars.delete(id);
    await refresh();
  }
}

async function installOrUpdate(id: string, version: string | null) {
  const t = ov!.tools.find((x) => x.id === id)!;
  progress.set(id, "Starting…");
  const p = refresh();
  try {
    await p;
    const v = await api.install(id, version);
    toast(`${t.name} ${v} is ready`);
  } catch (e) {
    const msg = String(e);
    if (msg.startsWith("PHYSICS:")) {
      const ok = await ask(`${msg.slice(8).trim()}\n\nInstall it anyway? The current version stays available to go back to.`, {
        title: `${t.name}: physics change`, kind: "warning",
      });
      if (ok) return guarded(id, () => api.install(id, version, true), `${t.name} updated`);
    } else {
      toast(msg, 15000);
    }
  } finally {
    progress.delete(id);
    bars.delete(id);
    await refresh();
  }
}

async function act(action: Action | string, id: string) {
  const t = ov!.tools.find((x) => x.id === id)!;
  switch (action) {
    case "open":
      return guarded(id, () => api.open(id));
    case "open-link":
      return guarded(id, () => api.open(id));
    case "start":
      // Launch: start the server, then open its window.
      return guarded(id, async () => {
        await api.start(id);
        await api.open(id);
      });
    case "stop": {
      if (t.state === "external") {
        const ok = await ask(
          `${t.name} is running outside the suite: a background service from its old installer, or a copy started by hand.\n\nStop it so the suite runs ${t.name} from now on? A background service is turned off at login too, so it doesn't come back.`,
          { title: `Stop ${t.name}`, kind: "warning", okLabel: "Stop it", cancelLabel: "Leave it running" },
        );
        if (!ok) return;
        return guarded(id, async () => {
          const what = await api.stop(id);
          if (what) toast(`${t.name}: ${what}`, 10000);
        });
      }
      return guarded(id, () => api.stop(id));
    }
    case "install":
      return installOrUpdate(id, null);
    case "update":
      return installOrUpdate(id, updates.get(id)?.latest?.version ?? null);
    case "log":
      selected = id;
      logsOpen.add(id);
      return render();
  }
}

async function fillLog(id: string) {
  const el = document.getElementById(`log-${id}`);
  if (!el) return;
  el.hidden = false;
  const atEnd = el.scrollTop + el.clientHeight >= el.scrollHeight - 8;
  el.textContent = (await api.log(id)) || "(empty)";
  if (atEnd) el.scrollTop = el.scrollHeight;
}

async function showLog(id: string) {
  if (logsOpen.has(id)) {
    logsOpen.delete(id);
    const el = document.getElementById(`log-${id}`);
    if (el) el.hidden = true;
  } else {
    logsOpen.add(id);
    await fillLog(id);
  }
}

async function act2(a: string, el: HTMLElement) {
  const id = el.dataset.id!;
  switch (a) {
    case "rollback":
      return guarded(id, () => api.rollback(id), "Switched back");
    case "browser":
      return openUrl(await api.url(id));
    case "reveal":
      return revealItemInDir(el.dataset.path!).catch(() => openPath(el.dataset.path!));
    case "log":
      return showLog(id);
    case "force-stop": {
      const ok = await ask("Force stop ignores work in progress (a print, a recording, RF on). Stop anyway?", { kind: "warning" });
      if (ok) return guarded(id, () => api.stop(id, true));
      return;
    }
    case "save":
      editing = false;
      return guarded(id, async () => {
        const ran = await saveToolSettings(id);
        toast(ran ?? "Saved. Restart the tool to apply.", ran ? 9000 : undefined);
      });
    case "hide":
    case "unhide": {
      const s = await api.toolSettings(id);
      s.hidden = a === "hide";
      return guarded(id, () => api.saveToolSettings(id, s));
    }
    case "prereqs": {
      const res = await api.prereqs(id).catch((e) => [{ label: "Check", ok: false, output: String(e), help_url: null }]);
      const log = document.getElementById(`log-${id}`)!;
      log.hidden = false;
      log.textContent = res.map((r) => `${r.ok ? "OK " : "MISSING "} ${r.label}\n${r.output}${r.help_url ? `\nDownload: ${r.help_url}` : ""}`).join("\n\n");
      return;
    }
    case "changelog":
      return showChangelog(id);
    case "versions": {
      const box = document.getElementById(`versions-${id}`)!;
      box.innerHTML = `<p class="muted">Loading…</p>`;
      try {
        const rels = await api.releases(id);
        box.innerHTML = rels.length
          ? rels.slice(0, 10).map((r) => `<div class="ver"><span class="mono">${esc(r.version)}</span>
              <span class="muted">${esc((r.date ?? "").slice(0, 10))}${r.physics ? " · physics change" : ""}</span>
              <button class="btn quiet" data-installv="${esc(r.version)}" data-id="${id}">Install this version</button></div>`).join("")
          : `<p class="muted">No releases published yet.</p>`;
      } catch (e) {
        box.innerHTML = `<p class="muted">${esc(e)}</p>`;
      }
      return;
    }
  }
}

/** The changelog of a tool (or "suite") in a dialog: newest first, the installed version marked. */
async function showChangelog(id: string) {
  const dlg = document.getElementById("cl-dialog") as HTMLDialogElement;
  const body = document.getElementById("cl-body")!;
  const tool = ov?.tools.find((t) => t.id === id);
  const name = id === "suite" ? "RFAM Suite" : tool?.name ?? id;
  const current = id === "suite" ? await getVersion() : tool?.current ?? null;
  document.getElementById("cl-title")!.textContent = `${name}: changelog`;
  body.innerHTML = `<p class="muted">Loading…</p>`;
  if (!dlg.open) dlg.showModal();
  try {
    body.innerHTML = renderChangelog(await api.changelog(id), current);
  } catch (e) {
    body.innerHTML = `<p class="muted">${esc(e)}</p>`;
  }
}

async function saveToolSettings(id: string) {
  const s = await api.toolSettings(id);
  document.querySelectorAll<HTMLInputElement>(`input[data-id="${id}"][data-setting]`).forEach((i) => {
    s.values[i.dataset.setting!] = i.value.trim();
  });
  const data = document.querySelector<HTMLInputElement>(`input[data-id="${id}"][data-toolfield="data_dir"]`)?.value.trim();
  const dev = document.querySelector<HTMLInputElement>(`input[data-id="${id}"][data-toolfield="dev_path"]`)?.value.trim();
  const tool = ov!.tools.find((t) => t.id === id)!;
  s.data_dir = data && data !== tool.data_dir ? data : s.data_dir;
  s.dev_path = dev || null;
  return api.saveToolSettings(id, s);
}

async function checkAll() {
  const btn = $("#check") as HTMLButtonElement;
  btn.disabled = true;
  btn.textContent = "Checking…";
  try {
    const [tools, suite] = await Promise.all([
      api.checkUpdates(),
      checkSuiteUpdate().catch(() => null),
    ]);
    updates = new Map(tools.map((u) => [u.id, u]));
    suiteUpdate = suite ?? null;
    $("#checked").textContent = `Checked ${new Date().toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`;
    const n = [...updates.values()].filter((u) => u.newer).length + (suiteUpdate ? 1 : 0);
    toast(n ? `${n} update${n === 1 ? "" : "s"} available` : "Everything is up to date");
  } finally {
    btn.disabled = false;
    btn.textContent = "Check for updates";
    render();
  }
}

async function updateAll() {
  const cands = updateAllCandidates(ov!.tools, updates);
  for (const t of cands) await installOrUpdate(t.id, updates.get(t.id)!.latest!.version);
  await checkAll();
}

// ------------------------------------------------------------------------------- wiring

document.addEventListener("click", async (ev) => {
  const target = ev.target as HTMLElement;
  const el = target.closest<HTMLElement>("[data-act],[data-act2],[data-tab],[data-pick],[data-installv],[data-update-all],[data-suite-update],[data-finish-install],[data-health],[data-build],[data-bstep],[data-bact],[data-bcat]");
  if (!el) {
    if (buildMenu) { buildMenu = false; drawBuilds(); }
    const app = target.closest<HTMLElement>("[data-sel]");
    if (app && app.dataset.sel !== selected) {
      selected = app.dataset.sel!;
      editing = false;
      logsOpen.clear();
      render();
    }
    return;
  }
  ev.preventDefault();
  const app = el.closest<HTMLElement>("[data-sel]");
  if (app && el.dataset.act) selected = app.dataset.sel!;
  if (el.dataset.bcat) {
    buildCat = el.dataset.bcat;
    drawBuilds();
    return;
  }
  if (el.dataset.tab) {
    if (el.dataset.trackGo && trackedBuild) { selBuild = trackedBuild; buildCat = "All"; }
    tab = el.dataset.tab as typeof tab;
    render();
    if (tab === "settings") renderSettings();
    if (tab === "health") {
      health ? renderHealth() : void runHealth();
      live = await api.healthNow();
      drawLive();
    }
    if (tab === "builds") await loadBuilds();
    if (tab === "phone") phone.show();
  } else if (el.dataset.build) {
    selBuild = el.dataset.build;
    openStep = null;
    buildMenu = false;
    buildForm = buildForm === "new" ? "new" : null;
    drawBuilds();
  } else if (el.dataset.bstep && !el.dataset.bact) {
    const s = el.dataset.bstep as BuildStepId;
    openStep = openStep === s ? null : s;
    drawBuilds();
  } else if (el.dataset.bact) {
    await buildAction(el);
  } else if (el.dataset.health === "run") await runHealth();
  else if (el.dataset.health === "diag") {
    const d = await pickPath({ directory: true, title: "Choose where to save the diagnostics zip" });
    if (typeof d === "string") {
      toast("Collecting logs and running the check…", 30000);
      await api.saveDiagnostics(d).then(
        (f) => toast(`Saved ${f}. Send that file; it has no tokens in it.`, 12000),
        (e) => toast(`Couldn't save diagnostics: ${e}`, 12000),
      );
    }
  }
  else if (el.dataset.health === "copy") {
    await navigator.clipboard.writeText(healthReport()).then(
      () => toast("Copied. Paste it into a message; it holds no tokens."),
      (e) => toast(`Couldn't copy: ${e}`),
    );
  } else if (el.dataset.act) await act(el.dataset.act, el.dataset.id!);
  else if (el.dataset.act2) await act2(el.dataset.act2, el);
  else if (el.dataset.installv) await installOrUpdate(el.dataset.id!, el.dataset.installv);
  else if (el.dataset.updateAll !== undefined) await updateAll();
  else if (el.dataset.finishInstall !== undefined) await api.finishInstall().catch((e) => toast(String(e), 12000));
  else if (el.dataset.suiteUpdate !== undefined && suiteUpdate) {
    let done = 0, total: number | null = null;
    const show = () => {
      const t = $("#toast");
      t.hidden = false;
      clearTimeout((toast as any).h);
      t.innerHTML = `<span>Downloading the suite update: ${esc(bytesText(done, total))}</span>` +
        barHtml(total ? done / total : 0, total !== null, "Suite update download", "toast-bar");
    };
    show();
    try {
      await suiteUpdate.downloadAndInstall((ev) => {
        if (ev.event === "Started") total = ev.data.contentLength ?? null;
        else if (ev.event === "Progress") done += ev.data.chunkLength;
        else if (ev.event === "Finished") { toast("Installing the suite update, then restarting…", 60000); return; }
        show();
      });
      await relaunch();
    } catch (e) {
      toast(`The suite update didn't install: ${e}`, 15000);
    }
  } else if (el.dataset.pick) {
    const p = await pickPath({ directory: el.dataset.pick === "folder" });
    if (typeof p !== "string") return;
    const key = el.dataset.for!;
    const sel = key.startsWith("@")
      ? `input[data-id="${el.dataset.id}"][data-toolfield="${key.slice(1)}"]`
      : `input[data-id="${el.dataset.id}"][data-setting="${key}"]`;
    const input = document.querySelector<HTMLInputElement>(sel);
    if (input) {
      input.value = p;
      editing = true;
    }
  }
});

$("#check").addEventListener("click", checkAll);

const phone = mountPhone($("#phone-tab"), () => tab === "phone", toast);

document.addEventListener("keydown", (ev) => {
  const app = (ev.target as HTMLElement).closest<HTMLElement>("[data-sel]");
  if (app && (ev.key === "Enter" || ev.key === " ") && ev.target === app) {
    ev.preventDefault();
    app.click();
  }
});

document.addEventListener("input", (ev) => {
  if ((ev.target as HTMLElement).closest("#tools-tab")) editing = true;
});

listen<[string, string]>("tool-progress", (e) => {
  const [id, line] = e.payload;
  const b = parseBar(line);
  if (b) bars.set(id, b);
  else progress.set(id, line);
  render();
});
listen("tools-changed", () => refresh());
listen<HealthNow>("health", (e) => {
  live = e.payload;
  drawLive();
});
// A tool linked something to the tracked build: show it, wherever the user is.
listen<Build>("build-linked", (e) => {
  const nb = e.payload;
  builds = builds.some((x) => x.id === nb.id) ? builds.map((x) => (x.id === nb.id ? nb : x)) : [nb, ...builds];
  if (tab === "builds") drawBuilds();
  const item = nb.steps.flatMap((st) => st.items).filter((i) => i.source && i.when).pop();
  if (item) toast(`${item.source} linked ${item.label} to ${nb.id}.`, 8000);
});
document.addEventListener("input", (ev) => {
  const t = ev.target as HTMLInputElement;
  if (t.id === "b-search") { buildQ = t.value; drawBuilds(); }
});
listen<typeof rig>("rig-status", (e) => {
  rig = e.payload;
  renderRunning();
});

getVersion().then((v) => ($("#suite-version").textContent = v));
$("#suite-version").addEventListener("click", () => showChangelog("suite"));
$("#cl-close").addEventListener("click", () => (document.getElementById("cl-dialog") as HTMLDialogElement).close());
api.needsInstallFix().then((p) => {
  installFix = p;
  render();
}).catch(() => {});
refresh();
loadBuilds();
setInterval(() => {
  if (!document.hidden) refresh();
}, 4000);
