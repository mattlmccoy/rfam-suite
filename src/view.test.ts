import { test } from "node:test";
import assert from "node:assert/strict";
import { buttonsFor, dotClass, groupBySteps, stateLabel, updateAllCandidates } from "./view.ts";
import type { ToolView, UpdateInfo } from "./types.ts";

const base: ToolView = {
  id: "vpi", name: "Printerface", step: "print", kind: "operator", summary: "", supported: true,
  pinned: false, source: "", state: "stopped", data_dir: "/d", hidden: false, settings: [],
  has_prereqs: false, working: false, current: "0.25.0",
};

const upd: UpdateInfo = {
  id: "vpi", current: "0.25.0", newer: true,
  latest: { version: "0.26.0", tag: "v0.26.0", notes: "", physics: false },
};

test("a stopped tool offers Start, and Update when newer", () => {
  assert.deepEqual(buttonsFor(base).map((b) => b.action), ["start"]);
  assert.deepEqual(buttonsFor(base, upd).map((b) => b.action), ["start", "update"]);
});

test("a running tool offers Open and Stop", () => {
  const t = { ...base, state: "running" as const };
  assert.deepEqual(buttonsFor(t).map((b) => b.action), ["open", "stop"]);
  assert.equal(dotClass(t), "on");
});

test("a tool running outside the suite can be opened and stopped (taken over)", () => {
  const t = { ...base, state: "external" as const };
  assert.deepEqual(buttonsFor(t).map((b) => b.action), ["open", "stop"]);
  assert.equal(stateLabel(t), "Running outside the suite");
});

test("not installed offers Install only, never Update", () => {
  const t = { ...base, state: "not_installed" as const, current: null };
  assert.deepEqual(buttonsFor(t, upd).map((b) => b.action), ["install"]);
});

test("links only open", () => {
  const t = { ...base, kind: "link" as const, url: "https://x" };
  assert.deepEqual(buttonsFor(t).map((b) => b.action), ["open-link"]);
});

test("Update all leaves HEATR (pinned) out", () => {
  const heatr = { ...base, id: "heatr", pinned: true };
  const m = new Map([["vpi", upd], ["heatr", { ...upd, id: "heatr" }]]);
  assert.deepEqual(updateAllCandidates([base, heatr], m).map((t) => t.id), ["vpi"]);
});

test("hidden tools are left out of the steps", () => {
  const g = groupBySteps(["print"], [base, { ...base, id: "x", hidden: true }]);
  assert.equal(g.get("print")!.length, 1);
});

test("a page of another tool only opens, and never offers Stop or Update", () => {
  const rip = { ...base, id: "rip", kind: "page" as const, url: "/rip.html" };
  assert.deepEqual(buttonsFor(rip, upd).map((b) => b.action), ["open"]);
  assert.equal(stateLabel(rip), "Ready");
  assert.deepEqual(buttonsFor({ ...rip, state: "running" as const }, upd).map((b) => b.action), ["open"]);
  const missing = { ...rip, state: "not_installed" as const, current: null };
  assert.equal(buttonsFor(missing)[0]!.disabled, true);
  assert.equal(stateLabel(missing), "Comes with RFAM Slicer");
});
