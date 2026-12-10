# RFAM Suite

One desktop app that installs, starts, updates and rolls back the RFAM lab tools, in the order they are used: simulate, grade and slice, print, sinter, measure.

It is free to build and free to install. It runs on macOS (Apple silicon and Intel) and Windows, and Linux works too.

| Step | Tool | How it runs |
|---|---|---|
| Simulate | HEATR (2D, 3D, FGM) | Local server on :8080, pinned (updates only when you choose) |
| Grade and slice | RFAM Slicer (with the Meteor stager) | Local server on :8765, released through a private Dropbox folder |
| Print | Vention printer interface (with Meteor) | Local operator on :8020 |
| Print | Ink delivery (IDS) | Opens the web app in a Chrome app window (Web Serial) |
| Sinter | T&C power (CXN) | Local operator on :8010 |
| Measure | FLIR studio | Local operator on :8000 |
| Bench | NanoVNA | Opens the web app in a Chrome app window |

## How it works

- The suite is a small Tauri 2 app (Rust, with a plain TypeScript UI). Each tool keeps its own repository and its own UI. The suite only installs a version, runs it on localhost and opens it in a window.
- Tool windows are Chrome (or Edge) app windows: no tabs or address bar, Chrome's engine, and Web Serial for IDS and NanoVNA. They use a separate browser profile inside the suite's folder. Without Chrome or Edge, tools open in the suite's own window instead (Settings, Open tools in).
- Every tool version is installed side by side under `<app data>/RFAM Suite/tools/<id>/versions/<version>/`, so **Roll back** is one click and instant.
- Python environments are built with [uv](https://docs.astral.sh/uv/), which the suite downloads if it is missing. Nobody installs Python by hand.
- Data you keep (HEATR outputs, slicer runs, printer jobs) lives in `tools/<id>/data/` and survives updates and rollbacks.
- Updates only happen when you click. The suite refuses to stop a tool that is busy (printing, recording, RF on, a HEATR job running) unless you force it. If a new version will not start, it goes back to the previous one by itself.
- HEATR is pinned. A HEATR release whose notes contain `[physics]` asks for a second confirmation, and **Update all** never touches it.

## Docs

- [Installing the suite](docs/install.md), including the one-time macOS and Windows prompts.
- [Releasing a tool](docs/releasing-a-tool.md): tag a version and the suite offers it.
- [The tool manifest](docs/manifest.md): `rfam-tool.json`, which tells the suite how to run a tool.
- [Phone companion](docs/phone.md): watch and STOP the rig from a phone, and run it with a control grant.

## Developing

```
npm ci
npm test            # UI logic tests
npm run tauri dev   # run the app
cd src-tauri && cargo test
```

On Linux you need the Tauri system packages (`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`).

`RFAM_SUITE_HOME=/some/folder` makes the suite keep everything in that folder instead of the normal app-data location, which is handy for testing.

## Releasing the suite

Bump `version` in `src-tauri/tauri.conf.json`, `package.json` and `src-tauri/Cargo.toml`, add a CHANGELOG entry and merge to main. The release workflow builds the Mac, Windows and Linux installers and publishes them with the updater files, and every installed suite offers the update. Until the free updater key is set up (see the comment at the top of `.github/workflows/release.yml`), builds land in a draft release for testing only.
