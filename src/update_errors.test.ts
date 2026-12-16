import { test } from "node:test";
import assert from "node:assert/strict";
import { updateErrorLines } from "./update_errors.ts";

const off = "couldn't look up api.github.com (DNS). This computer seems to be offline or between networks. Check the connection, then press Check for updates again.";

test("offline errors from several tools collapse into one line without URLs", () => {
  const lines = updateErrorLines([{ name: "Printerface", error: off }, { name: "FLIR studio", error: off }]);
  assert.equal(lines.length, 1);
  assert.match(lines[0], /Couldn't reach GitHub/);
  assert.doesNotMatch(lines[0], /https?:/);
});

test("other errors keep their tool name", () => {
  const lines = updateErrorLines([{ name: "HEATR", error: "this computer's GitHub access can't read this private repository (HTTP 403)." }, { name: "Printerface", error: off }]);
  assert.equal(lines.length, 2);
  assert.match(lines[1], /^HEATR: /);
});

test("no errors, no lines", () => assert.deepEqual(updateErrorLines([]), []));
