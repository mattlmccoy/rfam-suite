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
export function renderPhone(st: PhoneStatus, set: PhoneSettings, minutes: number): string {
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
    <p class="ph-lede">Watch the RF generator, printer and FLIR from a phone on the lab network, and STOP them from anywhere in the lab. The phone has no setup screens: runs are set up in each tool's own window, and the phone only follows and steps in during a run.</p>
    <label class="radio"><input type="checkbox" id="ph-on" ${set.enabled ? "checked" : ""}> Serve the phone app on this computer
      <small>${
        st.error
          ? `<span class="ph-err">${esc(st.error)}</span>`
          : st.listening
            ? `On. Phones open ${st.urls.map((u) => `<span class="mono">${esc(u)}</span>`).join(" or ") || "this computer's address"} (port ${st.port}).`
            : "Off. Nothing listens on the network while it is off."
      }</small></label>
    ${
      st.listening
        ? `<div class="field"><span>Phones<small>A paired phone can watch and STOP. Only a phone given control can turn RF on, change the setpoint, pause, spit, clean or record, and only until its time runs out.</small></span>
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
    ${st.deadman ? `<p class="ph-warn">RF was turned on from ${esc(st.deadman)}. If that phone stops checking in for ${st.deadman_s} s, the suite turns RF off.</p>` : ""}`
        : ""
    }
    <details class="ph-more"><summary>Safety and network</summary>
      <p>The phone's STOP calls the same e-stop as the desktop buttons. It depends on Wi-Fi, so the physical e-stop and the generator's front panel stay the stops to rely on. The tools' own limits, interlocks and protection apply to every phone request; the phone never arms the generator, moves an axis, or edits limits.</p>
      <label class="field"><span>RF dead-man<small>Seconds a phone that turned RF on may go quiet (locked, closed, out of Wi-Fi) before RF is turned off. 5 to 120.</small></span>
        <span class="row"><input id="ph-dm" type="number" min="5" max="120" value="${set.deadman_s}"></span></label>
      <label class="field"><span>Port<small>Default ${8790}.</small></span><span class="row"><input id="ph-port" type="number" min="1024" max="65535" value="${set.port}"></span></label>
      <label class="radio"><input type="checkbox" id="ph-any" ${set.any_network ? "checked" : ""}> Accept phones from any network
        <small>Off: only lab-network addresses (private ranges, Tailscale, and this computer's own campus block). Leave off unless a phone is refused.</small></label>
      <label class="field"><span>Alerts to the ntfy app (optional)<small>A topic URL such as https://ntfy.sh/a-long-random-name. Sends only short alerts like "Printer is done" or "RF generator tripped". Install the free ntfy app on the phone and subscribe to the same topic.</small></span>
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
};

/** Wire the tab: draws into `el` every 2 s while `visible()` is true. */
export function mountPhone(el: HTMLElement, visible: () => boolean, toast: (m: string, ms?: number) => void) {
  let minutes = 30;
  let timer = 0;
  const draw = async () => {
    if (!visible()) return;
    const [st, set] = await Promise.all([phoneApi.status(), phoneApi.settings()]);
    // Don't redraw over a half-typed setting.
    if (el.contains(document.activeElement) && (document.activeElement as HTMLElement).matches("input,select")) return;
    const open = el.querySelector<HTMLDetailsElement>(".ph-more")?.open;
    el.innerHTML = renderPhone(st, set, minutes);
    if (open) el.querySelector<HTMLDetailsElement>(".ph-more")!.open = true;
  };
  const show = () => {
    draw();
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
    if (t.id === "ph-on") {
      await phoneApi.save(await settingsFromForm()).catch((e) => toast(String(e), 9000));
      (t as HTMLInputElement).blur();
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
  });
  return { show };
}
