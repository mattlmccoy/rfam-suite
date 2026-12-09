// Launcher icons: one family (rounded tile, tinted fill, line glyph in the tool's colour).
// Glyphs are drawn on a 24-unit grid, stroke only, so they stay crisp at any size.
export interface Icon {
  color: string;
  glyph: string; // SVG elements, stroke="currentColor"
}

export const ICONS: Record<string, Icon> = {
  // Heat rising from a part: simulation of the RF heating.
  heatr: {
    color: "#ff7a45",
    glyph: `<path d="M7 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M12 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M17 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M4 20h16"/>`,
  },
  // Stacked layers: grading and slicing.
  "rfam-slicer": {
    color: "#b48cff",
    glyph: `<path d="M12 4 20 8l-8 4-8-4z"/><path d="m4 12 8 4 8-4"/><path d="m4 16 8 4 8-4"/>`,
  },
  // A drop: ink delivery.
  ids: {
    color: "#4c8dff",
    glyph: `<path d="M12 3.5c-2.8 4-6 7.4-6 10.8a6 6 0 0 0 12 0c0-3.4-3.2-6.8-6-10.8z"/><path d="M9.2 14.6c.3 1.6 1.4 2.6 3 2.7"/>`,
  },
  // Gantry, printhead and bed.
  vpi: {
    color: "#ffb454",
    glyph: `<path d="M3 6h18"/><rect x="9.5" y="6" width="5" height="6" rx="1"/><path d="M12 12v2"/><path d="M12 15.5v.5"/><path d="M5 19h14"/><path d="M5 6v13M19 6v13"/>`,
  },
  // Two plates with the RF field between them.
  tc: {
    color: "#ff5c8a",
    glyph: `<path d="M4 5h16"/><path d="M4 19h16"/><path d="M8 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/><path d="M12 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/><path d="M16 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/>`,
  },
  // A thermal camera.
  flir: {
    color: "#35d0c8",
    glyph: `<rect x="3" y="7" width="18" height="12" rx="2"/><circle cx="12" cy="13" r="3.5"/><path d="M8 7l1.5-2.5h5L16 7"/><path d="M17.5 10h.5"/>`,
  },
  // A Smith-chart circle: network analyser.
  nanovna: {
    color: "#68c4ff",
    glyph: `<circle cx="12" cy="12" r="8"/><path d="M4 12h16"/><circle cx="15" cy="12" r="5"/><path d="M20 12a8 8 0 0 0-8-8"/>`,
  },
};

const FALLBACK = ["#ffb454", "#4c8dff", "#b48cff", "#35d0c8", "#ff7a45"];

export function iconSvg(id: string, name: string, size = 72): string {
  const ic = ICONS[id];
  const color = ic?.color ?? FALLBACK[[...id].reduce((a, c) => a + c.charCodeAt(0), 0) % FALLBACK.length];
  const inner = ic
    ? `<g transform="translate(13 13) scale(1.25)" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${ic.glyph}</g>`
    : `<text x="28" y="35" text-anchor="middle" font-size="18" font-weight="600" fill="currentColor" font-family="IBM Plex Sans, system-ui, sans-serif">${name.slice(0, 2)}</text>`;
  // 56-unit tile; the 24-unit glyph is scaled to 30 units and centred.
  return `<svg class="app-svg" viewBox="0 0 56 56" width="${size}" height="${size}" style="color:${color}" aria-hidden="true">
    <rect x="0.75" y="0.75" width="54.5" height="54.5" rx="13" fill="#15181d" stroke="${color}" stroke-opacity=".55" stroke-width="1.5"/>
    <rect x="0.75" y="0.75" width="54.5" height="54.5" rx="13" fill="${color}" fill-opacity=".10"/>
    ${inner}
  </svg>`;
}
