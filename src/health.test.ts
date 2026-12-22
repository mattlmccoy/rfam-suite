import assert from "node:assert/strict";
import { test } from "node:test";
import { duration, memory, renderLive } from "./health.ts";
import type { HealthRow } from "./types.ts";

const row = (r: Partial<HealthRow> = {}): HealthRow => ({
  id: "vpi", name: "Printerface", status: "ok", states: ["print: paused"], problems: [],
  latency_ms: 12, uptime_s: 11100, mem_mb: 240.4, mem_rate: null, ...r,
});

test("durations read naturally", () => {
  assert.deepEqual([45, 720, 11100, 187200].map(duration), ["45 s", "12 min", "3 h 5 min", "2 d 4 h"]);
});

test("a memory trend is only claimed once there is one", () => {
  assert.equal(memory(row()), "240 MB");
  assert.equal(memory(row({ mem_rate: 3 })), "240 MB, steady");
  assert.equal(memory(row({ mem_rate: 61.2 })), "240 MB, +61 MB/h");
  assert.equal(memory(row({ mem_mb: null })), "");
});

test("the live list shows state, problems and escaped text", () => {
  const at = "2026-12-21T22:30:00-05:00";
  const html = renderLive({ at, rows: [row(), row({ status: "fail", problems: ["<b>stopped</b>"] })], events: [{ when: at, level: "alert", name: "Printerface", text: "print: paused → fault" }] }, true);
  assert.match(html, /print: paused · up 3 h 5 min · answers in 12 ms · 240 MB/);
  assert.match(html, /1 with a problem/);
  assert.match(html, /&lt;b&gt;stopped/);
  assert.match(html, /paused → fault/);
  assert.match(renderLive(null, false), /first look/);
});
