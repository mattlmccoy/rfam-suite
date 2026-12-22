// The live half of the Health tab: what is running now and what changed. Pure: data in, HTML out.
import type { HealthEvent, HealthNow, HealthRow } from "./types.ts";

const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);

/** 45 s, 12 min, 3 h 5 min, 2 d 4 h */
export function duration(s: number): string {
  if (s < 60) return `${Math.floor(s)} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const h = Math.floor(m / 60);
  return h < 24 ? `${h} h ${m % 60} min` : `${Math.floor(h / 24)} d ${h % 24} h`;
}

/** Under 10 MB/h is ordinary wobble. No trend is claimed until there is an hour of figures. */
export function memory(r: HealthRow): string {
  if (r.mem_mb === null) return "";
  const now = `${Math.round(r.mem_mb)} MB`;
  if (r.mem_rate === null) return now;
  return Math.abs(r.mem_rate) < 10 ? `${now}, steady` : `${now}, ${r.mem_rate > 0 ? "+" : "\u2212"}${Math.abs(Math.round(r.mem_rate))} MB/h`;
}

const DOT = { ok: "on", warn: "attn", fail: "bad" };
const WORD = { ok: "OK", warn: "Checking again", fail: "Problem" };

function row(r: HealthRow): string {
  const facts = [
    r.uptime_s !== null && `up ${duration(r.uptime_s)}`,
    r.latency_ms !== null && `answers in ${r.latency_ms} ms`,
    memory(r),
  ].filter(Boolean);
  return `<div class="hrow ${r.status}">
    <span class="dot ${DOT[r.status]}" title="${WORD[r.status]}"></span>
    <span class="hr-label">${esc(r.name)}</span>
    <span class="hr-detail">${r.problems.map((p) => `<span class="hr-problem">${esc(p)}</span>`).join("")}${[...r.states, ...facts].map((f) => esc(String(f))).join(" \u00b7 ")}</span>
  </div>`;
}

function event(e: HealthEvent): string {
  const at = new Date(e.when).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" });
  return `<div class="hrow">
    <span class="dot ${{ ok: "on", info: "off", alert: "bad" }[e.level]}"></span>
    <span class="hr-label">${esc(at)}</span>
    <span class="hr-detail">${esc(e.name)}: ${esc(e.text)}</span>
  </div>`;
}

export function renderLive(h: HealthNow | null, historyOpen: boolean): string {
  if (!h?.at) return `<p class="muted">The first look at the running programs takes a few seconds.</p>`;
  const bad = h.rows.filter((r) => r.status === "fail").length;
  const at = new Date(h.at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit", second: "2-digit" });
  return `<div class="hgroup hlive">
      <div class="hg-head"><span class="hg-name">Running now</span>
        <span class="muted">${bad ? `${bad} with a problem` : "No problems"}, ${esc(at)}</span></div>
      ${h.rows.map(row).join("")}
    </div>
    <details class="hgroup" data-hhistory ${historyOpen ? "open" : ""}>
      <summary><span class="hg-name">What changed</span><span class="muted">${h.events.length || "nothing yet"}</span></summary>
      <div class="hscroll">${h.events.map(event).join("")}</div>
    </details>`;
}
