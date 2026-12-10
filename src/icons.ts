// Launcher icons: one family (rounded tile, tinted fill, line glyph in the tool's colour).
// Glyphs are drawn on a 24-unit grid, stroke only, so they stay crisp at any size.
export interface Icon {
  color: string; // on dark
  light?: string; // on light (darker, for contrast on white)
  glyph: string; // SVG elements, stroke="currentColor"
}

export const ICONS: Record<string, Icon> = {
  // Heat rising from a part: simulation of the RF heating.
  heatr: {
    color: "#ff7a45",
    light: "#d0501a",
    glyph: `<path d="M7 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M12 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M17 17c-1.5-2 1.5-3 0-5s1.5-3 0-5"/><path d="M4 20h16"/>`,
  },
  // Stacked layers: grading and slicing.
  "rfam-slicer": {
    color: "#b48cff",
    light: "#7344d4",
    glyph: `<path d="M12 4 20 8l-8 4-8-4z"/><path d="m4 12 8 4 8-4"/><path d="m4 16 8 4 8-4"/>`,
  },
  // A page turned into dots: the RIP (PDF or image to printer layers).
  rip: {
    color: "#e08cd6",
    light: "#a8379b",
    glyph: `<path d="M6 3.5h8l4 4v13H6z"/><path d="M14 3.5v4h4"/><path d="M9 11.5h.01M12 11.5h.01M15 11.5h.01M9 14.5h.01M12 14.5h.01M15 14.5h.01M9 17.5h.01M12 17.5h.01"/>`,
  },
  // A drop: ink delivery.
  ids: {
    color: "#4c8dff",
    light: "#2160e0",
    glyph: `<path d="M12 3.5c-2.8 4-6 7.4-6 10.8a6 6 0 0 0 12 0c0-3.4-3.2-6.8-6-10.8z"/><path d="M9.2 14.6c.3 1.6 1.4 2.6 3 2.7"/>`,
  },
  // Gantry, printhead and bed.
  vpi: {
    color: "#ffb454",
    light: "#b06a00",
    glyph: `<path d="M3 6h18"/><rect x="9.5" y="6" width="5" height="6" rx="1"/><path d="M12 12v2"/><path d="M12 15.5v.5"/><path d="M5 19h14"/><path d="M5 6v13M19 6v13"/>`,
  },
  // Two plates with the RF field between them.
  tc: {
    color: "#ff5c8a",
    light: "#cf2d63",
    glyph: `<path d="M4 5h16"/><path d="M4 19h16"/><path d="M8 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/><path d="M12 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/><path d="M16 8c-1 1.3 1 2.7 0 4s1 2.7 0 4"/>`,
  },
  // A thermal camera.
  flir: {
    color: "#35d0c8",
    light: "#0b8f88",
    glyph: `<rect x="3" y="7" width="18" height="12" rx="2"/><circle cx="12" cy="13" r="3.5"/><path d="M8 7l1.5-2.5h5L16 7"/><path d="M17.5 10h.5"/>`,
  },
  // A Smith-chart circle: network analyser.
  // A part inside the CT gantry ring, with the beam across it.
  voxelbench: {
    color: "#9fb4ff",
    light: "#4a5fd0",
    glyph: `<circle cx="12" cy="12" r="9"/><path d="M9 10l3-1.5 3 1.5v4l-3 1.5-3-1.5z"/><path d="M9 10l3 1.5 3-1.5M12 11.5v4"/><path d="M3 12h3M18 12h3" stroke-dasharray="1 1.5"/>`,
  },
  nanovna: {
    color: "#68c4ff",
    light: "#1784c7",
    glyph: `<circle cx="12" cy="12" r="8"/><path d="M4 12h16"/><circle cx="15" cy="12" r="5"/><path d="M20 12a8 8 0 0 0-8-8"/>`,
  },
};

const FALLBACK = ["#ffb454", "#4c8dff", "#b48cff", "#35d0c8", "#ff7a45"];
const LIGHT: Record<string, string> = {"#ff7a45": "#d0501a", "#b48cff": "#7344d4", "#4c8dff": "#2160e0", "#ffb454": "#b06a00", "#ff5c8a": "#cf2d63", "#35d0c8": "#0b8f88", "#68c4ff": "#1784c7"};

export function iconSvg(id: string, name: string, size = 72): string {
  const ic = ICONS[id];
  const color = ic?.color ?? FALLBACK[[...id].reduce((a, c) => a + c.charCodeAt(0), 0) % FALLBACK.length];
  const light = ic?.light ?? LIGHT[color] ?? color;
  const inner = ic
    ? `<g transform="translate(13 13) scale(1.25)" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${ic.glyph}</g>`
    : `<text x="28" y="35" text-anchor="middle" font-size="18" font-weight="600" fill="currentColor" font-family="IBM Plex Sans, system-ui, sans-serif">${name.slice(0, 2)}</text>`;
  // 56-unit tile; the 24-unit glyph is scaled to 30 units and centred.
  return `<svg class="app-svg" viewBox="0 0 56 56" width="${size}" height="${size}" style="--ic:${color};--ic-l:${light}" aria-hidden="true">
    <rect class="tile" x="0.75" y="0.75" width="54.5" height="54.5" rx="13" stroke-width="1.5"/>
    <rect class="tint" x="0.75" y="0.75" width="54.5" height="54.5" rx="13"/>
    ${inner}
  </svg>`;
}
