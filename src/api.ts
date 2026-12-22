import { invoke } from "@tauri-apps/api/core";
import type { Overview, Release, ToolSettings, UpdateInfo, Check, HealthNow, Build } from "./types.ts";

export const api = {
  overview: () => invoke<Overview>("overview"),
  checkUpdates: () => invoke<UpdateInfo[]>("check_updates"),
  releases: (id: string) => invoke<Release[]>("releases", { id }),
  /** The tool's CHANGELOG.md, or the suite's own for "suite"; null when there is none. */
  changelog: (id: string) => invoke<string | null>("changelog", { id }),
  install: (id: string, version: string | null, confirmPhysics = false) =>
    invoke<string>("install_version", { id, version, confirmPhysics }),
  rollback: (id: string) => invoke<string>("rollback", { id }),
  start: (id: string) => invoke<void>("start_tool", { id }),
  /** Stops a tool; for one running outside the suite, answers what was done. */
  stop: (id: string, force = false) => invoke<string>("stop_tool", { id, force }),
  needsInstallFix: () => invoke<string | null>("needs_install_fix"),
  finishInstall: () => invoke<void>("finish_install"),
  /** Opens the tool's window; answers where it opened ("Google Chrome", "suite", "browser"…). */
  open: (id: string) => invoke<string>("open_tool", { id }),
  url: (id: string) => invoke<string>("tool_url", { id }),
  /** "opened": the tool took the file itself; "copied": only the tool was opened. */
  handOff: (id: string, path: string) => invoke<"opened" | "copied">("hand_off", { id, path }),
  log: (id: string) => invoke<string>("tool_log", { id }),
  logPath: (id: string) => invoke<string>("log_path", { id }),
  suiteSettings: () =>
    invoke<{
      github_token_set: boolean;
      lab_key_path?: string | null;
      dropbox_release_dir?: string | null;
      window_mode: "chrome" | "suite" | "browser";
      browser_path?: string | null;
      stop_on_close: boolean;
      browser_found?: string | null;
      browser_found_path?: string | null;
    }>("suite_settings"),
  saveSuiteSettings: (
    githubToken: string | null,
    dropboxReleaseDir: string | null,
    windowMode: string,
    browserPath: string | null,
    stopOnClose: boolean,
  ) => invoke<void>("save_suite_settings", { githubToken, dropboxReleaseDir, windowMode, browserPath, stopOnClose }),
  useLabKey: (path: string) => invoke<void>("use_lab_key", { path }),
  makeLabKey: (dir: string) => invoke<string>("make_lab_key", { dir }),
  toolSettings: (id: string) => invoke<ToolSettings>("tool_settings", { id }),
  saveToolSettings: (id: string, settings: ToolSettings) => invoke<string | null>("save_tool_settings", { id, settings }),
  builds: () => invoke<Build[]>("list_builds"),
  createBuild: (part: string, note: string, category: string) => invoke<Build>("create_build", { part, note, category }),
  editBuild: (id: string, part: string, note: string, category: string) => invoke<Build>("edit_build", { id, part, note, category }),
  duplicateBuild: (id: string) => invoke<Build>("duplicate_build", { id }),
  archiveBuild: (id: string, archived: boolean) => invoke<Build>("archive_build", { id, archived }),
  deleteBuild: (id: string) => invoke<void>("delete_build", { id }),
  deletedBuilds: () => invoke<Build[]>("deleted_builds"),
  restoreBuild: (id: string) => invoke<Build>("restore_build", { id }),
  unlinkBuildItem: (id: string, step: string, index: number) => invoke<Build>("unlink_build_item", { id, step, index }),
  currentBuild: () => invoke<string | null>("current_build"),
  setCurrentBuild: (id: string | null) => invoke<void>("set_current_build", { id }),
  linkBuildItem: (id: string, step: string, label: string, path: string) =>
    invoke<Build>("link_build_item", { id, step, label, path }),
  setBuildStep: (id: string, step: string, state: string, title: string) =>
    invoke<Build>("set_build_step", { id, step, state, title }),
  exportBuild: (id: string, dest: string) => invoke<string>("export_build", { id, dest }),
  saveDiagnostics: (dest: string) => invoke<string>("save_diagnostics", { dest }),
  healthNow: () => invoke<HealthNow>("health_now"),
  checkComputer: () => invoke<Check[]>("check_computer"),
  prereqs: (id: string) =>
    invoke<{ label: string; ok: boolean; output: string; help_url?: string | null }[]>("check_prereqs", { id }),
};
