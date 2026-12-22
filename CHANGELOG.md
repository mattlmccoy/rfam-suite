# Changelog

## 0.1.34

- Health tab (was "Check computer"): every 30 seconds the suite looks at each running tool, the browser pages and the computer, and shows whether each answers, how long it has been up, its memory trend and what it is doing (print paused, RF output, recording, IDS link). It only reads; it never starts, stops or restarts anything.
- Alerts, on this computer and through phone alerts, once per problem: a tool stopped answering for three looks, was restarted, its memory climbs 40 MB an hour or more, a paused print changes state, the motion controller or RF generator faults or loses its link, the IDS stops reporting or raises an alarm, the disk or memory runs low, or Windows is set to sleep or waiting to restart while a tool is busy.
- The history is kept in the suite folder under health/ and goes into Save diagnostics.
- A tool that crashes while it is busy (a print, a recording, a sinter) is now left stopped with an alert instead of being restarted. Idle tools are still restarted up to three times.
- tools/overnight-health.ps1: the same watching as a standalone Windows script.

## 0.1.33

- Builds: track one build at a time. The tracked build shows as an amber pill in the top bar on every tab. Tools started while it is tracked get its ID and can link their runs, jobs and recordings to it themselves (docs/build-links.md); each link says which tool made it and when.
- Builds can be renamed, re-noted, given a category, duplicated, archived and deleted. Delete moves the record to Deleted builds, where it can be restored; linked files are never touched. Single links can be removed and a step can be reset.
- The build list is grouped by category, with category chips and a search box.

## 0.1.32

- Release build only: the Mac installer is built on an Intel runner (still one universal app for Apple silicon and Intel). Apple-silicon runners kept cancelling for capacity, which held Macs at 0.1.28. Includes everything from 0.1.29 to 0.1.31.

## 0.1.31

- The phone app also says Printerface (Rig tile, its screen title and the not-running card).

## 0.1.30

- The printer console is now called Printerface (tile, Builds hand-off, phone alerts). Its id stays `vpi`, so installed versions, data folders and settings are unchanged.

## 0.1.29

- Check for updates no longer shows a raw network error when the computer briefly has no internet or DNS (for example right after waking). Each GitHub request retries twice (after 1 s and 3 s); if GitHub still can't be reached, the banner shows one plain line instead of one error per tool. The details go to the suite log.

## 0.1.28

- Progress bars for installs and updates. Installing or updating a tool shows one bar on its tile and in its panel: downloading (measured from the release's size), unpacking (file by file), then setting up the Python environment and the post-install steps (such as PySpin), which can't be measured and show a moving bar. The suite's own update shows megabytes downloaded out of the total.

## 0.1.27

- Tools start with UTF-8 output (PYTHONUTF8, PYTHONIOENCODING). On Windows, Python wrote the tool log in the ANSI code page (cp1252), so HEATR 2.3.0 crashed at start printing the Quit button symbol (UnicodeEncodeError) and the suite kept restarting it.

## 0.1.26

- Check this computer: when the lab key file this computer read has been moved or deleted, the Lab key row warns that the file is gone and that the token read from it is still in use, instead of failing with "cannot find the file specified". If a key file is elsewhere in the lab Dropbox it names it, and the suite switches to it on its next start.

## 0.1.26

- FLIR studio: PySpin is found and repaired for FLIR versions whose own `rfam-tool.json` lists the **Install PySpin** step without the wheel search or start-up check (FLIR 0.4.72 to 0.4.74). A release's step keeps the catalog's `find` and `repair_check` when it has none, so updating FLIR no longer loses PySpin.

## 0.1.25

- FLIR studio: starting FLIR checks that its Python can import PySpin. If it can't (for example a version installed by a suite older than 0.1.21, or an update that found no wheel), the suite runs the **Install PySpin** step first, using its kept copy of the wheel or the usual search. It tries once per installed version per session, so a computer without the wheel doesn't search on every start. The tool log records what happened.
- Catalog: post-install steps can carry a `repair_check`, a command run in the installed version's environment before each start; when it fails, the step runs again.

## 0.1.24

- FLIR studio: the PySpin search reaches the lab's SDK folder deep in Dropbox (up to 8 folders down, e.g. research/binderjet/code/sdk-4.4.0.246) and skips code and Python environment folders.

## 0.1.23

- Phone tab on Windows: detects Windows Firewall inbound block rules for the suite (left when Windows' "Allow access?" prompt is cancelled; a block rule overrides every allow rule, so phones time out) and offers **Allow the suite through Windows Firewall**. With administrator approval it disables those rules (kept, not deleted) and adds an inbound allow rule for the suite program.
- **Accept phones from any network** saves when ticked. Before, it only saved with the Save button, and the tab's redraw put the box back to the saved value.
- When the suite turns away a phone address outside the lab-network ranges (for example a wired lab PC and phones on campus Wi-Fi in a different address block), the Phone tab names the address and offers to accept any network, and the phone sees an explanation instead of a JSON error.

## 0.1.22

- Changelogs: each tool's panel has a **Changelog** button that shows the tool's full version history, newest first, with the installed version marked and newer versions flagged "new". Click the suite's version number (top left) for the suite's own changelog. HEATR shows its engine changelog.

## 0.1.21

- FLIR studio finds PySpin by itself. If the "PySpin wheel" setting is empty, installing or updating FLIR looks in Downloads, Desktop, the Spinnaker install folder and the lab Dropbox for Teledyne's spinnaker_python wheel for Python 3.12, or the .zip/.tar.gz it ships in. It keeps a copy under the suite's vendor/pyspin folder, so later versions still find it after the download is deleted. The setting can also point at the .zip now.

## 0.1.20

- Picking a PySpin wheel in a tool's settings (FLIR studio) now installs it into the installed version right away, then asks you to restart the tool. Before, it only took effect on the next FLIR install, so a camera stayed "PySpin importable: no" on a computer that already had FLIR. A failed wheel install is now reported instead of skipped.

## 0.1.19

- Phone app: no more tabs. The Rig page is home; tap the RF generator, FLIR or Printer tile to open its screen, and "‹ Rig" goes back. Tools that only report status (HEATR, the slicer) are listed under "Other running tools".
- Phone app and Phone tab wording is now technical and exact (ROI max, ETA, spit count, clean duration, dead-man heartbeat, axis motion).

## 0.1.18

- New Phone tab: a phone companion for runs. Turn it on, click "Pair a phone" and scan the code; the phone opens a small web app (no app store, works on iPhone and Android) with three screens: Rig, RF run (power, reflected, trip status, FLIR ROI temperatures) and Printer (layer, ETA, printhead spit and clean). Off by default; nothing listens on the network until it's turned on.
- A paired phone starts in monitor mode: it can watch and STOP (the same e-stops as the desktop buttons). Give one phone control at the desk for 10 to 120 minutes to let it turn RF on (only when the generator is already armed at the desk, with a press-and-hold), set power inside the generator's limit, pause, resume or abort a print, spit, clean, and start or stop a FLIR recording.
- RF dead-man: if the phone that turned RF on stops checking in for 15 s (adjustable), the suite turns RF off. Only lab-network addresses are accepted unless you allow any network. Every phone action is logged in the companion log with the phone's name. Optional short alerts through the free ntfy app.

## 0.1.17

- The app row fits a 1440-pixel window again with the new RIP tile (slightly narrower tiles); on a smaller window the row scrolls on its own instead of pushing the page and the panel below off the right edge.

## 0.1.16

- One obvious place for each job. The RIP (PDF or image to printer layers) has its own tile next to RFAM Slicer. It comes with the slicer (same install, version and Hot Folder), and Launch starts the slicer if needed and opens the RIP in its own window.
- Clearer tile descriptions: RFAM Slicer is the one place to turn an STL into a print job; HEATR is for simulation studies; the RIP is for PDFs and images made elsewhere.
- Builds tab buttons now say what they do: "Open in Slicer" and "Open job in Printer". Putting a job in the Hot Folder stays the slicer's (or the RIP's) "Send to Hot Folder".

## 0.1.15

- Builds tab: the hand-off button now passes the file itself. "Send to Slicer" opens RFAM Slicer with the linked STL, job file, PDF or image already loaded (a PDF or image opens on the RIP page), and "Send to printer" opens the Printer console with the linked job selected. This needs RFAM Slicer 0.1.2 and Printer 0.38.2; with older versions, and for the other tools, the path is still copied to paste in.

## 0.1.14

- Builds tab: one entry per part, followed from Simulate through Grade and slice, Print, RF sinter and Measure. Each step shows one line; click it to see the linked runs, jobs and recordings. Link files or folders, mark a step done or failed, and use the one hand-off button on the step that's next (it opens the next tool and copies the last linked path). "Export record" writes the build as JSON plus a readable summary for the lab notebook.
- Check computer: "Save diagnostics…" writes one zip with logs, versions, settings and the check, with every GitHub token removed.
- Rig strip: while instruments run, a line above the apps shows what each is doing (printing, RF on, recording).
- Desktop notification when a print, recording, RF run or slicer job finishes.

## 0.1.13

- Check computer: the "Check again" and "Copy report" buttons now respond.

## 0.1.12

- New "Check computer" tab: one pass over disk space, uv, Chrome/Edge, the lab key, GitHub access to every tool's releases, the token's expiry (warns 30 days ahead), each installed tool's Python environments, folder settings such as the Hot Folder, and whether another program holds a tool's port. Problems, things to look at and unknowns are never shown as OK. "Copy report" copies a plain-text summary with no tokens in it.

## 0.1.11

- Lab key: the folder and file pickers say what they are for, Settings explains that "Save a lab key for the lab…" writes the file into the folder you choose, and a key file that is not plain JSON (TextEdit rich text) gets a message saying so.

## 0.1.10

- Lab key: new lab computers get access to private tools (HEATR, RFAM Slicer) from a "RFAM Suite lab key.json" file in the lab's shared Dropbox. The suite finds it on start and re-reads it, so replacing the token in that one file reaches every computer. Settings > Private tools can use a key file or save one for the lab. A typed token still works and overrides the key.

## 0.1.9

- VoxelBench (CT) joins the launcher in a new Measure step after RF sinter. It opens in its own Chrome or Edge window and reads scan folders from disk; scans are never uploaded.

## 0.1.8

- The RFAM Slicer installs from its private GitHub release, with its bundled HEATR (Python 3.12) and stager (Python 3.14) environments set up automatically, and a MetPrint hot folder setting.

## 0.1.7

- Stop now really stops a tool that runs as a macOS login item (FLIR, the RF generator, the printer). The service runs the server through a wrapper (uv), so Stop looks up the whole parent chain to find and turn off the login item. Before, only the server was killed and macOS restarted it.

## 0.1.6

- Light mode: buttons no longer show a light line along their top edge.

## 0.1.5

- Light mode. Settings, Appearance: Match system (default), Light or Dark. It changes right away and follows the system when set to match.
- The RFAM Slicer installs from its private GitHub repo with the same read-only token as HEATR (add rfam-slicer to the token's repositories).

## 0.1.4

- Tools running outside the suite (an old installer's background service, or a copy started by hand) say so on their tile and can be stopped. A macOS background service is turned off at login too, so the suite runs that tool from then on.
- If macOS is running the suite from a temporary copy (right after a download), a banner offers to finish the install, so self-updates work.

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
