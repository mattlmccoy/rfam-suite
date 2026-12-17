import { test } from "node:test";
import assert from "node:assert/strict";
import { categories, renderBuilds, visible, type BuildsView } from "./builds.ts";
import type { Build } from "./types.ts";

const mk = (id: string, part: string, category: string, archived = false): Build => ({ id, part, created: "Dec 17", category, archived, steps: [] });
const all = [mk("B-1217-01", "Cube graded", "Cube DOE"), mk("B-1216-01", "Tamper", ""), mk("B-1215-01", "Old ink", "Ink", true)];
const view = (o: Partial<BuildsView> = {}): BuildsView => ({ builds: all, deleted: [], sel: null, open: null, tracked: null, cat: "All", q: "", showArchived: false, showDeleted: false, menu: false, form: null, ...o });

test("categories skip archived builds and name empty ones Uncategorized", () => {
  assert.deepEqual(categories(all), ["Cube DOE", "Uncategorized"]);
});

test("visible filters by category and search, never shows archived", () => {
  assert.deepEqual(visible(all, "All", "").map((b) => b.id), ["B-1217-01", "B-1216-01"]);
  assert.deepEqual(visible(all, "Cube DOE", "").map((b) => b.id), ["B-1217-01"]);
  assert.deepEqual(visible(all, "All", "tamp").map((b) => b.id), ["B-1216-01"]);
  assert.deepEqual(visible(all, "All", "ink"), []);
});

test("the tracked build is marked and says so", () => {
  const html = renderBuilds(view({ tracked: "B-1217-01", sel: "B-1217-01" }));
  assert.match(html, /Tracking<\/span>/);
  assert.match(html, /Stop tracking/);
  assert.doesNotMatch(renderBuilds(view({ sel: "B-1217-01" })), /Stop tracking/);
  assert.match(renderBuilds(view({ sel: "B-1217-01" })), /Track this build/);
});

test("deleted builds can be restored from the list", () => {
  const html = renderBuilds(view({ deleted: [{ ...mk("B-1201-01", "Gone", ""), deleted: "Dec 1" }], showDeleted: true }));
  assert.match(html, /data-bact="restore" data-id="B-1201-01"/);
});

test("part names are escaped", () => {
  assert.doesNotMatch(renderBuilds(view({ builds: [mk("B-1217-02", "<img src=x>", "a&b")] })), /<img src=x>/);
});
