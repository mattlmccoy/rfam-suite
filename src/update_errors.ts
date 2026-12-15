/** Update-check errors as banner lines. "Offline" errors (GitHub not reachable at all) are the same
 *  for every tool, so they collapse into one line instead of one per tool. */
export const OFFLINE_MARK = "seems to be offline";

export function updateErrorLines(errs: { name: string; error: string }[]): string[] {
  const offline = errs.filter((e) => e.error.includes(OFFLINE_MARK));
  const other = errs.filter((e) => !e.error.includes(OFFLINE_MARK));
  const lines = other.map((e) => `${e.name}: ${e.error}`);
  if (offline.length) {
    lines.unshift("Couldn't reach GitHub, so updates weren't checked. This computer seems to be offline or between networks; press Check for updates once it's connected.");
  }
  return lines;
}
