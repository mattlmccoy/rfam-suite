// Phone tab: turn the phone companion on, pair phones, and give one of them control for a while.
import { invoke } from "@tauri-apps/api/core";

export interface PhoneStatus {
  enabled: boolean;
  listening: boolean;
  port: number;
  error: string | null;
  urls: string[];
  devices: { id: string; name: string; paired_at: string; last_seen_s: number | null }[];
  grant: { device: string; name: string; remaining_s: number } | null;
  pairing: { code: string; url: string; qr_svg: string; remaining_s: number } | null;
  deadman: string | null;
  deadman_s: number;
  /** A phone address turned away as "not the lab network" in the last 10 minutes. */
  refused?: string | null;
}
/** Windows Firewall inbound block rules for the suite program (Windows only). */
export interface PhoneFirewall {
  applies: boolean;
  blocking: string[];
  error: string | null;
}
export interface PhoneSettings {
  enabled: boolean;
  port: number;
  any_network: boolean;
  deadman_s: number;
  ntfy: string | null;
}

const esc = (s: unknown) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

export const ago = (s: number | null) =>
  s == null ? "not seen since the suite started" : s < 10 ? "connected now" : s < 120 ? `${s} s ago` : s < 7200 ? `${Math.round(s / 60)} min ago` : `${Math.round(s / 3600)} h ago`;
export const mmss = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;

/** The Phone tab's HTML. Pure, so it can be tested without the app. */
export function renderPhone(st: PhoneStatus, set: PhoneSettings, minutes: number, fw: PhoneFirewall | null = null, fixing = false): string {
  const devs = st.devices
    .map((d) => {
      const has = st.grant?.device === d.id;
      return `<div class="ph-dev"><div><b>${esc(d.name)}</b><small>${esc(ago(d.last_seen_s))} · paired ${esc(d.paired_at)}</small></div>
        <span class="row">${
          has
            ? `<span class="ph-ctl mono">Control · ${mmss(st.grant!.remaining_s)} left</span><button class="btn" data-ph="end">End control</button>`
            : `<button class="btn accent" data-ph="grant" data-dev="${esc(d.id)}" ${st.listening ? "" : "disabled"}>Give control for ${minutes} min</button>`
        }<button class="btn quiet" data-ph="forget" data-dev="${esc(d.id)}">Remove</button></span></div>`;
    })
    .join("");
  return `<div class="settings phone">
    <h1>Phone</h1>
    <p class="ph-lede">Phone companion on the lab network: live readouts and STOP for the RF generator, printer and FLIR, plus run controls for one phone with a control grant. No setup functions: arming, limits, ramps, ROIs and jobs stay in each tool's own window.</p>
    <label class="radio"><input type="checkbox" id="ph-on" ${set.enabled ? "checked" : ""}> Serve the phone app on this computer
      <small>${
        st.error
          ? `<span class="ph-err">${esc(st.error)}</span>`
          : st.listening
            ? `On. Phones open ${st.urls.map((u) => `<span class="mono">${esc(u)}</span>`).join(" or ") || "this computer's address"} (port ${st.port}).`
            : "Off. Nothing listens on the network while it is off."
      }</small></label>
    ${
      st.listening && fw?.blocking.length
        ? `<div class="ph-warn"><b>Windows Firewall blocks phones.</b> It has inbound block rules for the suite (${fw.blocking.map(esc).join(", ")}), usually left by a cancelled "Allow access?" prompt. A block rule overrides every allow rule.
          <span class="row"><button class="btn accent" data-ph="fw-fix" ${fixing ? "disabled" : ""}>${fixing ? "Waiting for administrator approval…" : "Allow the suite through Windows Firewall"}</button></span>
          <small>Disables those block rules (kept, not deleted) and adds an inbound allow rule for the suite. Windows asks for administrator approval.</small></div>`
        : ""
    }
    ${
      st.listening && st.refused && !set.any_network
        ? `<div class="ph-warn"><b>Refused a phone at <span class="mono">${esc(st.refused)}</span>.</b> That address is outside the lab-network ranges (this computer's campus block differs from the Wi-Fi block).
          <span class="row"><button class="btn" data-ph="any-on">Accept phones from any network</button></span></div>`
        : ""
    }
    ${
      st.listening
        ? `<div class="field"><span>Phones<small>Paired phones get readouts and STOP. Only the phone with the control grant can enable RF, change the setpoint, pause, spit, clean or record, until the grant expires.</small></span>
      ${devs || `<p class="ph-none">No phones paired yet.</p>`}
      <span class="row"><button class="btn" data-ph="pair">Pair a phone</button>
        <label class="ph-min">Control time <select id="ph-min">${[10, 30, 60, 120].map((m) => `<option ${m === minutes ? "selected" : ""}>${m}</option>`).join("")}</select> min</label></span></div>
    ${
      st.pairing
        ? `<div class="ph-pair"><div class="ph-qr">${st.pairing.qr_svg}</div><div><b>Scan with the phone's camera</b>
          <p>Or open <span class="mono">${esc(st.pairing.url.split("#")[0])}</span> and type <b class="mono ph-code">${esc(st.pairing.code)}</b>.</p>
          <small>Works once, for ${mmss(st.pairing.remaining_s)} more.</small><br><button class="btn quiet" data-ph="cancel-pair">Cancel</button></div></div>`
        : ""
    }
    ${st.deadman ? `<p class="ph-warn">Dead-man active: RF was enabled from ${esc(st.deadman)}. RF disables if that phone misses heartbeats for ${st.deadman_s} s.</p>` : ""}`
        : ""
    }
    <details class="ph-more"><summary>Safety and network</summary>
      <p>Phone STOP calls the same e-stop endpoints as the desktop buttons. It depends on Wi-Fi, so the hardware e-stop and the generator front panel remain the primary stops. Every phone request passes through the tools' own limits, interlocks and protection; the phone cannot arm the generator, command axis motion or edit limits.</p>
      <label class="field"><span>RF dead-man<small>Heartbeat timeout for RF enabled from a phone: RF disables after this many seconds without a heartbeat (screen lock, app closed, Wi-Fi loss). 5 to 120 s.</small></span>
        <span class="row"><input id="ph-dm" type="number" min="5" max="120" value="${set.deadman_s}"></span></label>
      <label class="field"><span>Port<small>Default ${8790}.</small></span><span class="row"><input id="ph-port" type="number" min="1024" max="65535" value="${set.port}"></span></label>
      <label class="radio"><input type="checkbox" id="ph-any" ${set.any_network ? "checked" : ""}> Accept phones from any network
        <small>Off: only lab-network addresses (private ranges, Tailscale, and this computer's own campus block). Turn on when the computer is wired and phones use campus Wi-Fi in a different address block. Saves when ticked.</small></label>
      <label class="field"><span>Alerts to the ntfy app (optional)<small>A topic URL such as https://ntfy.sh/a-long-random-name. Sends only short alerts like "Printerface is done" or "RF generator tripped". Install the free ntfy app on the phone and subscribe to the same topic.</small></span>
        <span class="row"><input id="ph-ntfy" value="${esc(set.ntfy ?? "")}" spellcheck="false" placeholder="https://ntfy.sh/…"></span></label>
      <span class="row"><button class="btn" data-ph="save">Save</button></span>
    </details>
  </div>`;
}

export const phoneApi = {
  status: () => invoke<PhoneStatus>("companion_status"),
  settings: () => invoke<PhoneSettings>("companion_settings"),
  save: (settings: PhoneSettings) => invoke<PhoneStatus>("save_companion_settings", { settings }),
  pair: () => invoke<unknown>("companion_pair"),
  cancelPair: () => invoke<void>("companion_cancel_pair"),
  grant: (device: string, minutes: number) => invoke<void>("companion_grant", { device, minutes }),
  endGrant: () => invoke<void>("companion_end_grant"),
  forget: (device: string) => invoke<void>("companion_forget", { device }),
  firewall: () => invoke<PhoneFirewall>("companion_firewall"),
  firewallFix: () => invoke<PhoneFirewall>("companion_firewall_fix"),
};

/** Wire the tab: draws into `el` every 2 s while `visible()` is true. */
export function mountPhone(el: HTMLElement, visible: () => boolean, toast: (m: string, ms?: number) => void) {
  let minutes = 30;
  let timer = 0;
  let fw: PhoneFirewall | null = null;
  let fixing = false;
  // PowerShell takes a second or two: check when the tab opens and when the server comes on, not every redraw.
  const checkFirewall = () =>
    phoneApi
      .firewall()
      .then((f) => (fw = f))
      .catch(() => (fw = null))
      .finally(draw);
  const draw = async () => {
    if (!visible()) return;
    const [st, set] = await Promise.all([phoneApi.status(), phoneApi.settings()]);
    // Don't redraw over a half-typed setting.
    if (el.contains(document.activeElement) && (document.activeElement as HTMLElement).matches("input,select")) return;
    const open = el.querySelector<HTMLDetailsElement>(".ph-more")?.open;
    el.innerHTML = renderPhone(st, set, minutes, fw, fixing);
    if (open) el.querySelector<HTMLDetailsElement>(".ph-more")!.open = true;
  };
  const show = () => {
    draw();
    checkFirewall();
    clearInterval(timer);
    timer = window.setInterval(() => (visible() ? draw() : clearInterval(timer)), 2000);
  };
  const settingsFromForm = async (): Promise<PhoneSettings> => {
    const cur = await phoneApi.settings();
    const v = (id: string) => el.querySelector<HTMLInputElement>(id);
    return {
      enabled: v("#ph-on")?.checked ?? cur.enabled,
      port: Number(v("#ph-port")?.value || cur.port),
      any_network: v("#ph-any")?.checked ?? cur.any_network,
      deadman_s: Number(v("#ph-dm")?.value || cur.deadman_s),
      ntfy: v("#ph-ntfy")?.value.trim() || null,
    };
  };
  el.addEventListener("change", async (ev) => {
    const t = ev.target as HTMLElement;
    if (t.id === "ph-min") minutes = Number((t as HTMLSelectElement).value);
    // Checkboxes save at once; otherwise the next redraw would show the saved (old) value again.
    if (t.id === "ph-on" || t.id === "ph-any") {
      await phoneApi.save(await settingsFromForm()).catch((e) => toast(String(e), 9000));
      (t as HTMLInputElement).blur();
      if (t.id === "ph-on") checkFirewall();
    }
    draw();
  });
  el.addEventListener("click", async (ev) => {
    const b = (ev.target as HTMLElement).closest<HTMLElement>("[data-ph]");
    if (!b) return;
    const d = b.dataset;
    const run = (p: Promise<unknown>, ok?: string) => p.then(() => ok && toast(ok)).catch((e) => toast(String(e), 9000)).finally(draw);
    if (d.ph === "pair") run(phoneApi.pair());
    if (d.ph === "cancel-pair") run(phoneApi.cancelPair());
    if (d.ph === "grant") run(phoneApi.grant(d.dev!, minutes), `Control given for ${minutes} min.`);
    if (d.ph === "end") run(phoneApi.endGrant(), "Phone control ended.");
    if (d.ph === "forget") run(phoneApi.forget(d.dev!), "Phone removed. It has to pair again.");
    if (d.ph === "save") run(settingsFromForm().then(phoneApi.save), "Saved.");
    if (d.ph === "any-on") run(phoneApi.settings().then((cur) => phoneApi.save({ ...cur, any_network: true })), "Phones from any network are accepted now.");
    if (d.ph === "fw-fix") {
      fixing = true;
      draw();
      phoneApi
        .firewallFix()
        .then((f) => {
          fw = f;
          toast(f.blocking.length ? "Some block rules are still on: see the Phone tab." : "Windows Firewall now lets phones reach the suite.", 7000);
        })
        .catch((e) => toast(String(e), 9000))
        .finally(() => {
          fixing = false;
          draw();
        });
    }
  });
  return { show };
}
