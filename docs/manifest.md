# The tool manifest (`rfam-tool.json`)

Each tool release carries an `rfam-tool.json` at its root. The suite has a built-in copy of every manifest in `catalog/catalog.json` (used before anything is installed); once a version is installed, the manifest inside that version wins, so a release can change how it is run. The step and id always come from the catalog.

```json
{
  "id": "vpi",
  "name": "Printerface",
  "step": "print",
  "kind": "operator",
  "summary": "One line shown on the card.",
  "pinned": false,
  "setup": { "python": "3.12", "uv_project": "backend" },
  "run": {
    "argv": ["vpi-serve", "--port", "{port}"],
    "cwd": "data",
    "port": 8020,
    "health": "/api/health",
    "ui": "/",
    "ready_timeout_s": 60,
    "env": {}
  },
    "busy": [
    { "url": "/api/status", "path": "print.state", "any_of": ["running", "paused"], "label": "a print is running" }
  ],
  "settings": [
    { "key": "VPI_IP", "label": "MachineMotion IP", "arg": "--ip" }
  ],
  "post_install": [],
  "prereqs": []
}
```

## Fields

| Field | Meaning |
|---|---|
| `kind` | `operator` (the suite installs and runs it) or `link` (opens `url` in the browser). |
| `pinned` | Updates only when chosen one by one; never part of **Update all**. |
| `platforms` | Optional list (`mac`, `win`, `linux`); empty means all. |
| `source` | Catalog only: `github` + `asset`, or `dropbox` (folder name under the release folder). |
| `setup.python` | Python version uv installs for the tool. |
| `setup.uv_project` | Folder with a `pyproject.toml`; installed with `uv sync --no-dev` (`--frozen` when there is a `uv.lock`). |
| `setup.requirements` | Or a requirements file installed into a uv venv. |
| `run.argv` | Command. A bare name is looked up in the tool's venv first. |
| `run.cwd` | `install` (the version folder) or `data` (the kept data folder). |
| `run.port`, `run.port_env` | Port to serve on; `port_env` passes it as an environment variable too. |
| `run.health` | Path that must answer 2xx before the tool counts as running. |
| `data_links` | Folders inside the install that are really kept data. They are linked to `data/<name>` so they survive updates. |
| `busy` | JSON checks; if any matches, stop and update are refused. A check that can't be read counts as busy. `path` is dotted, with `[]` for every item of a list. Use `any_of` for values or `truthy: true`. |
| `settings` | Per-computer values shown in the details panel, passed as `env` and/or `arg`. `kind` can be `text`, `folder` or `file`. |
| `post_install` | Commands run after the environment is built, e.g. installing a local wheel. `when_setting` skips it while that setting is empty. |
| `prereqs` | Commands whose success means the computer is ready (shown under **Check prerequisites**). |

Placeholders in `argv`, `env` and `post_install`: `{port}`, `{data}`, `{install}`, `{uv}`, `{venv_python}`, `{setting:KEY}`.
