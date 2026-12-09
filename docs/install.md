# Installing RFAM Suite

Download the installer for your computer from the [latest release](https://github.com/mattlmccoy/rfam-suite/releases/latest):

| Computer | File |
|---|---|
| Mac with Apple silicon (M1 and later) | `RFAM.Suite_<version>_aarch64.dmg` |
| Intel Mac | `RFAM.Suite_<version>_x64.dmg` |
| Windows | `RFAM.Suite_<version>_x64-setup.exe` |
| Linux | `.AppImage` or `.deb` |

## The one-time "unknown developer" prompt

The suite is free, so it is not signed with a paid Apple or Microsoft certificate. Each computer shows one warning the first time, and never again after that.

**macOS.** Open the `.dmg` and drag RFAM Suite to Applications. Open it once; macOS says it can't check the app. Go to **System Settings, Privacy & Security**, scroll down and click **Open Anyway**, then confirm.

**Windows.** Run the installer. If SmartScreen says "Windows protected your PC", click **More info**, then **Run anyway**.

Later updates of the suite itself are downloaded by the suite, not the browser, so they should not show the prompt again.

## First run

Install Google Chrome (or use Microsoft Edge, which every Windows computer has). Tools open as Chrome app windows; the suite finds the browser by itself.


1. Open **Settings** in the suite.
   - **Dropbox release folder**: the shared `RFAM Suite Releases` folder in GaTech Dropbox. This is where the RFAM Slicer comes from. Dropbox must be signed in and syncing on this computer.
   - **GitHub token**: only needed while HEATR's repository is private. A fine-grained token with read access to `mattlmccoy/heatr` contents is enough. It is stored only on this computer, readable by your user only.
2. Click **Install** on each tool this computer needs. A printer PC needs the printer interface; a bench PC needs CXN and FLIR; a design laptop needs HEATR and the slicer.
3. Fill in each tool's settings in its details panel (printer IP, CXN serial port, FLIR experiments folder and so on).

### FLIR camera computers

The FLIR studio needs Teledyne's Spinnaker SDK, which cannot be redistributed. Install the Spinnaker SDK from Teledyne FLIR yourself, download the matching PySpin wheel for Python 3.12, and point the FLIR **PySpin wheel** setting at it. The suite installs the wheel into FLIR's environment and checks it with the **Check prerequisites** button.

## Where things live

| | macOS | Windows |
|---|---|---|
| Suite data | `~/Library/Application Support/RFAM Suite` | `%APPDATA%\RFAM Suite` |
| A tool's versions | `tools/<id>/versions/<version>/` | same |
| A tool's kept data | `tools/<id>/data/` | same |
| Logs | `tools/<id>/logs/` | same |

Uninstalling the suite leaves that folder in place, so data is never lost by accident.
