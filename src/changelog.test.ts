import { test } from "node:test";
import assert from "node:assert/strict";
import { parseChangelog, renderChangelog, cmpVersion, renderBody } from "./changelog.ts";

const MD = `# Changelog

Intro text.

## 0.4.72 (2026-12-10)

### Fixed
- Collection moves on **Windows** update the \`index\`.

## 0.4.71

- Offload copy works on Windows.
  - lab-storage 0.1.1

## v0.4.70 - 2026-11-17

- Faster library list.
`;

test("parses version sections newest first", () => {
  const e = parseChangelog(MD);
  assert.deepEqual(e.map((x) => x.version), ["0.4.72", "0.4.71", "0.4.70"]);
  assert.match(e[0].body, /### Fixed/);
});

test("marks the installed version and flags newer ones", () => {
  const h = renderChangelog(MD, "0.4.71");
  assert.match(h, /0\.4\.72 \(2026-12-10\)<\/span> <span class="cl-tag new">new/);
  assert.match(h, /0\.4\.71<\/span> <span class="cl-tag">installed/);
  assert.doesNotMatch(h, /v0\.4\.70 - 2026-11-17<\/span> <span/);
});

test("escapes and renders a small markdown subset", () => {
  const h = renderBody("- a <b> **bold** `x`\n  - nested\ntext");
  assert.equal(h, "<ul><li>a &lt;b&gt; <strong>bold</strong> <code>x</code></li><ul><li>nested</li></ul></ul><p>text</p>");
});

test("no changelog says so", () => {
  assert.match(renderChangelog(null, "1.0.0"), /no changelog yet/);
  assert.match(renderChangelog("# Nothing", null), /no changelog yet/);
});

test("compares versions numerically", () => {
  assert.equal(cmpVersion("0.4.10", "0.4.9"), 1);
  assert.equal(cmpVersion("1.0.0", "1.0.0"), 0);
  assert.equal(cmpVersion("x", "1.0.0"), 0);
});
