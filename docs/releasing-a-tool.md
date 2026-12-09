# Releasing a tool

The suite never builds anything. It only installs zips that were released on purpose.

## Public tools on GitHub (printer, CXN, FLIR, HEATR)

Each repository has `.github/workflows/rfam-release.yml` and `rfam-tool.json`.

1. Bump the version in the code (`__version__` for the printer and FLIR, `frontend/package.json` for CXN, `VERSION` for HEATR). For the printer, add a `## <version>` section to `CHANGELOG.md`; it becomes the release notes.
2. Merge to `main`. The workflow sees a version with no Release yet, builds the UI, zips the tracked files plus the built UI as `rfam-tool-<id>-<version>.zip`, and publishes Release `v<version>`. Merges that don't change the version do nothing.
3. Every computer sees it the next time someone clicks **Check for updates**.

Pushing a `v<version>` tag, or running the workflow by hand from the Actions tab, also works.

HEATR is the exception for now: its workflow only runs on a pushed tag, so a HEATR release is always a deliberate step.

If a pushed tag and the code version disagree, the workflow fails and nothing is published.

### Physics releases (HEATR)

If a HEATR release can change results, put `[physics]` in a commit subject in that release (or in the release notes). The suite then shows a warning and asks for a second confirmation before installing it, and **Update all** skips it. The previous version stays installed, so you can roll back and compare.

## The RFAM Slicer (private, Dropbox)

The slicer and the Meteor stager stay off GitHub. They are published into the shared Dropbox release folder from the Mac:

```
python3 scripts/publish_dropbox.py \
  --tool rfam-slicer --version 0.4.0 \
  --source ~/code/put_github_repos_here/rfam-slicer \
  --bundle meteor-tools="$HOME/GaTech Dropbox/.../software/meteor/tools" \
  --release-dir "$HOME/GaTech Dropbox/.../RFAM Suite Releases" \
  --notes "What changed"
```

- It zips every file git tracks or would track (committed or not), so pinned files ship exactly as they are, and never includes ignored folders such as runs, uploads and venvs.
- It refuses to overwrite a version that already exists. Bump the version instead.
- Never add `meteor/sw` (vendor installers and backups) or vendor documentation. Use `--exclude` if a bundled folder contains them.
- Add `--physics` when results can change.

## Rolling back

Every computer keeps the current version, the previous one and one more. **Roll back** in a tool's details panel switches back instantly, and the tool's data folder is shared by all versions.
