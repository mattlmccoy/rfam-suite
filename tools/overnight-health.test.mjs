// Runs the script in Windows PowerShell against stand-ins for the tools. Windows only.
import { test } from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const script = join(dirname(fileURLToPath(import.meta.url)), "overnight-health.ps1");
const listen = (h) => new Promise((ok) => { const s = http.createServer(h).listen(0, "127.0.0.1", () => ok(s)); });

test("reports real changes, sends only GETs", { skip: process.platform !== "win32", timeout: 240000 }, async () => {
  const seen = [];
  const print = { state: "paused", layer: 40, n_layers: 127, reason: "" };
  let idsAge = 0.5, statusCalls = 0;
  const printer = await listen((q, r) => {
    seen.push(`${q.method} ${q.url}`);
    r.setHeader("Content-Type", "application/json");
    if (q.url === "/api/ids/status") return r.end(JSON.stringify({ age_s: idsAge, status: { connection: "CONNECTED", run: 1, alarm: "" } }));
    if (q.url === "/api/status") {
      statusCalls++;
      if (statusCalls === 3) { print.state = "error"; idsAge = 99; }
      return r.end(JSON.stringify({ print, controller: { state: "connected", read_error: null, fault_reasons: [], heater: { on: false }, telemetry: { estop_triggered: false } } }));
    }
    r.end("{}");
  });
  // FLIR stand-in: answers its first two health checks, then goes away.
  let n = 0;
  const flir = await listen((q, r) => {
    seen.push(`${q.method} ${q.url}`);
    if (q.url === "/api/health" && ++n > 2) return q.socket.destroy();
    r.setHeader("Content-Type", "application/json");
    r.end(JSON.stringify({ state: "idle" }));
  });
  const dir = mkdtempSync(join(tmpdir(), "rfam-health-"));
  const args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script, "-Samples", "7", "-IntervalSeconds", "1", "-LogDir", dir,
    "-PrinterPort", printer.address().port, "-FlirPort", flir.address().port, "-RfPort", 1, "-HeatrPort", 2, "-SlicerPort", 3, "-ChromePort", 4].map(String);
  const out = await new Promise((ok) => {
    const p = spawn("powershell", args); let o = "";
    p.stdout.on("data", (d) => (o += d)); p.stderr.on("data", (d) => (o += d));
    p.on("close", (code) => ok({ code, o }));
  });
  printer.close(); flir.close();
  const log = readFileSync(join(dir, "alerts.log"), "utf8");
  console.log(log);
  assert.equal(out.code, 0, out.o);
  assert.match(log, /Watching: Printerface, FLIR studio, IDS/);
  assert.equal(log.match(/ALERT Printerface: the print is now 'error'/g)?.length, 1);
  assert.equal(log.match(/ALERT FLIR studio is running but not answering/g)?.length, 1, "alerts once, not every check");
  assert.equal(log.match(/ALERT IDS screen stopped reporting/g)?.length, 1);
  assert.doesNotMatch(log, /Could not finish|was restarted|RF generator/);
  assert.ok(seen.length && seen.every((s) => s.startsWith("GET ")), "only GETs");
  assert.match(readFileSync(join(dir, "samples.csv"), "utf8"), /Printerface,True,\d+,\d+,[\d.]+,"print paused; motion connected"/);
});

test("the script has no command that could stop, start or change a program", () => {
  const code = readFileSync(script, "utf8").replace(/<#[\s\S]*?#>/, "");
  assert.doesNotMatch(code, /Stop-Process|taskkill|Restart-|Start-Process|Stop-Service|\.Kill\(|Page\.reload|\/json\/close|Set-ItemProperty|powercfg \/(change|set)/i);
  assert.ok([...code].every((c) => c.charCodeAt(0) < 128), "ASCII only: Windows PowerShell reads files without a BOM as ANSI");
});
