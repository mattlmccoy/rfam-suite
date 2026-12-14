import { test } from "node:test";
import assert from "node:assert/strict";
import { barHtml, barText, bytesText, overall, parseBar } from "./progress.ts";

test("reads the suite's bar lines and ignores text lines", () => {
  assert.deepEqual(parseBar("\u0001download\u00010.425"), { stage: "download", frac: 0.425 });
  assert.deepEqual(parseBar("\u0001env\u0001-"), { stage: "env", frac: null });
  assert.equal(parseBar("Downloading FLIR studio 0.4.74"), null);
  assert.equal(parseBar("\u0001nonsense\u00010.5"), null);
});

test("the overall bar only moves forward across stages", () => {
  const seq = ["\u0001download\u00010", "\u0001download\u00011", "\u0001unpack\u00010.5", "\u0001env\u0001-", "\u0001steps\u0001-"]
    .map((l) => overall(parseBar(l)!).value);
  for (let i = 1; i < seq.length; i++) assert.ok(seq[i]! >= seq[i - 1]!);
  assert.equal(overall(parseBar("\u0001env\u0001-")!).known, false);
});

test("labels stages in technical terms", () => {
  assert.equal(barText({ stage: "download", frac: 0.426 }), "Downloading 42%");
  assert.equal(barText({ stage: "env", frac: null }), "Setting up the Python environment…");
  assert.equal(bytesText(3 * 1048576, 12 * 1048576), "3.0 of 12 MB");
});

test("escapes the label and marks an unmeasured bar busy", () => {
  const h = barHtml(0.5, false, "<x>");
  assert.ok(h.includes("busy"));
  assert.ok(h.includes("&lt;x&gt;"));
  assert.ok(!h.includes("aria-valuenow"));
});
