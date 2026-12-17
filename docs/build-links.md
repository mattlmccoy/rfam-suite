# Linking tool outputs to the tracked build

One build at a time is **tracked** (Builds tab, "Track this build"; amber pill in the top bar).
Every tool the suite starts while a build is tracked gets three environment variables:

| Variable | Example |
|---|---|
| `RFAM_BUILD_ID` | `B-1217-01` |
| `RFAM_BUILD_LINK_URL` | `http://127.0.0.1:8791/builds/link` (first free port 8791-8799; read it, don't hardcode) |
| `RFAM_BUILD_TOKEN` | random hex, new each time the suite starts |

No variables = no tracked build when the tool started. Say so in the tool ("Not linked: no build
was tracked when this tool started") instead of failing. The environment is fixed at start: a build
tracked later reaches the tool only after a restart.

When a run, export, print or recording finishes, POST:

```
POST $RFAM_BUILD_LINK_URL
Authorization: Bearer $RFAM_BUILD_TOKEN
Content-Type: application/json

{"build": "B-1217-01", "step": "simulate|slice|print|sinter|measure",
 "label": "Auto setup solve +z@000", "path": "/absolute/path/that/exists",
 "source": "rfam-slicer 0.1.11", "state": "done|running|failed"}
```

`state` is optional: without it the step's state is left alone. The step's title becomes the
file or folder name. Answers: `200 {"ok":true,"build":{…}}`, `401` bad token, `404` unknown build,
`422` bad step, state, JSON or path (relative or missing), each `{"ok":false,"error":"…","reason":"…"}` (same text in both).

The server listens on 127.0.0.1 only (src-tauri/src/buildlink.rs).
