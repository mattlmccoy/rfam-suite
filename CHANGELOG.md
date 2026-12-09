# Changelog

## 0.1.3

- Running HEATR or the slicer from a local checkout finds its own environment (such as HEATR's .venv312).
- The slicer starts with `python -m slicer --port`, which opens no extra browser tab.
- Releases publish themselves once every build is attached.

## 0.1.2

- A Stop button on each running tile.
- Closing a tool's window stops the tool after 15 seconds, never while it is busy (Settings can turn this off).

## 0.1.1

- Plainer message when a tool's GitHub repository is private or the token can't read it.
- IDS and NanoVNA notes now say they open in their own Chrome or Edge window.

## 0.1.0

- First version: tool ladder by step, install, start, stop, open, update, roll back.
- GitHub Releases and private Dropbox folder sources, sha256 checked.
- Busy checks for the printer, CXN, FLIR and HEATR before any stop or update.
- Pinned HEATR with a second confirmation for `[physics]` releases.
- Suite self-update through the free Tauri updater.
- Launcher home screen: one icon per tool, left to right in print-process order.
- Tools open as Chrome or Edge app windows; Launch brings an open window to the front.
