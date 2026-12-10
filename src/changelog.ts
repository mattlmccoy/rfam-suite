// Changelogs: each tool's CHANGELOG.md ("## <version> ..." sections, newest first), shown in the
// tool's panel with the installed version marked and anything newer flagged.

export interface Entry {
  version: string;
  heading: string;
  body: string;
}

const esc = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** Sections of a changelog. A section's version is the first x.y.z in its "## " heading. */
export function parseChangelog(md: string): Entry[] {
  const out: Entry[] = [];
  let cur: Entry | null = null;
  for (const line of md.replace(/\r\n/g, "\n").split("\n")) {
    const h = /^##\s+(.*)$/.exec(line);
    if (h) {
      const v = /v?(\d+\.\d+\.\d+)/.exec(h[1]);
      cur = { version: v ? v[1] : "", heading: h[1].trim(), body: "" };
      out.push(cur);
    } else if (cur) {
      cur.body += line + "\n";
    }
  }
  for (const e of out) e.body = e.body.trim();
  return out;
}

/** -1, 0, 1 like a comparator; unparsable versions sort as equal. */
export function cmpVersion(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  if (pa.length !== 3 || pb.length !== 3 || [...pa, ...pb].some(Number.isNaN)) return 0;
  for (let i = 0; i < 3; i++) if (pa[i] !== pb[i]) return pa[i] < pb[i] ? -1 : 1;
  return 0;
}

function inline(s: string): string {
  return esc(s)
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
}

/** A small, safe Markdown subset: "### " sub-headings, "- " bullets (two-space nesting), text. */
export function renderBody(md: string): string {
  const html: string[] = [];
  let open = 0;
  const close = (to: number) => {
    while (open > to) {
      html.push("</ul>");
      open--;
    }
  };
  for (const raw of md.split("\n")) {
    const b = /^(\s*)[-*]\s+(.*)$/.exec(raw);
    if (b) {
      const depth = Math.floor(b[1].length / 2) + 1;
      while (open < depth) {
        html.push("<ul>");
        open++;
      }
      close(depth);
      html.push(`<li>${inline(b[2])}</li>`);
      continue;
    }
    close(0);
    const h = /^###\s+(.*)$/.exec(raw);
    if (h) html.push(`<h5>${inline(h[1])}</h5>`);
    else if (raw.trim()) html.push(`<p>${inline(raw.trim())}</p>`);
  }
  close(0);
  return html.join("");
}

/** The changelog as HTML: newest first, the installed version marked, newer ones flagged. */
export function renderChangelog(md: string | null, current: string | null, limit = 40): string {
  if (!md) return `<p class="muted">This tool has no changelog yet.</p>`;
  const entries = parseChangelog(md);
  if (!entries.length) return `<p class="muted">This tool has no changelog yet.</p>`;
  const shown = entries.slice(0, limit);
  const items = shown.map((e) => {
    const rel = current && e.version ? cmpVersion(e.version, current) : 0;
    const tag =
      current && e.version === current
        ? ` <span class="cl-tag">installed</span>`
        : rel > 0
          ? ` <span class="cl-tag new">new</span>`
          : "";
    const open = rel > 0 || (current !== null && e.version === current) || (!current && e === shown[0]);
    return `<details class="cl-entry"${open ? " open" : ""}><summary><span class="mono">${esc(e.heading)}</span>${tag}</summary>${renderBody(e.body)}</details>`;
  });
  const more = entries.length > limit ? `<p class="muted">${entries.length - limit} older versions in CHANGELOG.md.</p>` : "";
  return `<div class="changelog">${items.join("")}${more}</div>`;
}
