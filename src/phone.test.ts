import { test } from "node:test";
import assert from "node:assert/strict";
import { renderPhone, ago, mmss, type PhoneStatus, type PhoneSettings } from "./phone.ts";

const set: PhoneSettings = { enabled: true, port: 8790, any_network: false, deadman_s: 15, ntfy: null };
const base: PhoneStatus = {
  enabled: true, listening: true, port: 8790, error: null, urls: ["http://10.0.0.5:8790/"],
  devices: [{ id: "a1", name: "Matt <iPhone>", paired_at: "2026-12-10 00:10", last_seen_s: 3 }],
  grant: null, pairing: null, deadman: null, deadman_s: 15,
};

test("lists phones escaped, with a control button", () => {
  const h = renderPhone(base, set, 30);
  assert.match(h, /Matt &lt;iPhone&gt;/);
  assert.match(h, /Give control for 30 min/);
  assert.match(h, /connected now/);
});

test("shows who has control and the countdown", () => {
  const h = renderPhone({ ...base, grant: { device: "a1", name: "Matt", remaining_s: 605 } }, set, 30);
  assert.match(h, /Control · 10:05 left/);
  assert.match(h, /End control/);
});

test("off: says nothing listens and hides pairing", () => {
  const h = renderPhone({ ...base, listening: false, enabled: false }, { ...set, enabled: false }, 30);
  assert.match(h, /Nothing listens/);
  assert.doesNotMatch(h, /Pair a phone/);
});

test("time helpers", () => {
  assert.equal(mmss(65), "1:05");
  assert.equal(ago(null), "not seen since the suite started");
  assert.equal(ago(300), "5 min ago");
});

test("the phone app's tool icons match the suite's", async () => {
  const { ICONS } = await import("./icons.ts");
  const { readFileSync } = await import("node:fs");
  const html = readFileSync(new URL("../src-tauri/companion/index.html", import.meta.url), "utf8");
  for (const id of ["tc", "flir", "vpi", "heatr", "rfam-slicer", "ids", "rip"]) {
    assert.ok(html.includes(JSON.stringify(ICONS[id].glyph)), `phone icon for ${id} differs from src/icons.ts`);
    assert.ok(html.includes(JSON.stringify(ICONS[id].color)), `phone colour for ${id} differs`);
  }
});

test("Windows Firewall block rules get a fix button", () => {
  const fw = { applies: true, blocking: ["rfam-suite.exe", "rfam-suite.exe"], error: null };
  assert.match(renderPhone(base, set, 30, fw), /Allow the suite through Windows Firewall/);
  assert.match(renderPhone(base, set, 30, fw, true), /Waiting for administrator approval/);
  assert.doesNotMatch(renderPhone(base, set, 30, { ...fw, blocking: [] }), /Windows Firewall blocks/);
  assert.doesNotMatch(renderPhone(base, set, 30, null), /Windows Firewall blocks/);
});

test("a refused phone address offers to accept any network", () => {
  const h = renderPhone({ ...base, refused: "128.61.3.4" }, set, 30);
  assert.match(h, /Refused a phone at <span class="mono">128\.61\.3\.4/);
  assert.match(h, /data-ph="any-on"/);
  assert.doesNotMatch(renderPhone({ ...base, refused: "128.61.3.4" }, { ...set, any_network: true }, 30), /Refused a phone/);
});
