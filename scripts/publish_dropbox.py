#!/usr/bin/env python3
"""Publish a private tool (the RFAM Slicer) to the shared Dropbox release folder.

Nothing goes to GitHub. The suite on every computer reads the same folder:

    <release folder>/<tool>/index.json
    <release folder>/<tool>/<tool>-<version>.zip

Usage:
    python3 publish_dropbox.py --tool rfam-slicer --version 0.4.0 \\
        --source ~/code/put_github_repos_here/rfam-slicer \\
        --bundle meteor-tools=~/GaTech\\ Dropbox/.../software/meteor/tools \\
        --release-dir ~/GaTech\\ Dropbox/.../RFAM\\ Suite\\ Releases \\
        --notes "Magic wand STEP solve"

What goes in the zip: every file in --source that git tracks or would track (working-tree
contents, committed or not, so the versions the slicer pins by sha256 ship exactly as they are),
plus the same for each --bundle folder under the given name. Ignored files (runs/, uploads/,
venvs, logs) are never included.
--exclude drops paths by prefix (e.g. vendor folders that must never be copied).

The zip is written next to the index under a temporary name and renamed when complete, and the
index is replaced atomically, so a computer reading mid-sync sees the old release or the new one.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import subprocess
import sys
import zipfile
from pathlib import Path


def tracked_files(root: Path) -> list[str]:
    out = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=root, check=True, capture_output=True
    ).stdout
    return [p for p in out.decode().split("\0") if p and (root / p).is_file()]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def write_atomic(path: Path, data: bytes) -> None:
    tmp = path.with_name(path.name + f".tmp-{os.getpid()}")
    tmp.write_bytes(data)
    os.replace(tmp, path)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tool", required=True)
    ap.add_argument("--version", required=True)
    ap.add_argument("--source", required=True, type=Path)
    ap.add_argument("--bundle", action="append", default=[], help="NAME=PATH, another git folder to include")
    ap.add_argument("--exclude", action="append", default=[], help="path prefix to leave out")
    ap.add_argument("--release-dir", required=True, type=Path)
    ap.add_argument("--notes", default="")
    ap.add_argument("--physics", action="store_true", help="mark as a physics change (results may change)")
    args = ap.parse_args(argv)

    src = args.source.expanduser().resolve()
    if not (src / "rfam-tool.json").is_file():
        print(f"warning: {src}/rfam-tool.json not found; the suite will use its built-in catalog entry", file=sys.stderr)
    tool_dir = args.release_dir.expanduser() / args.tool
    tool_dir.mkdir(parents=True, exist_ok=True)
    name = f"{args.tool}-{args.version}.zip"
    final = tool_dir / name
    if final.exists():
        print(f"{final} already exists; bump the version instead of replacing a release", file=sys.stderr)
        return 1

    tmp = tool_dir / (name + f".tmp-{os.getpid()}")
    excl = tuple(e.strip("/") for e in args.exclude)
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as z:
        for rel in tracked_files(src):
            if excl and rel.startswith(excl):
                continue
            z.write(src / rel, rel)
        for b in args.bundle:
            label, _, path = b.partition("=")
            broot = Path(path).expanduser().resolve()
            for rel in tracked_files(broot):
                full = f"{label}/{rel}"
                if excl and full.startswith(excl):
                    continue
                z.write(broot / rel, full)
    os.replace(tmp, final)

    index_path = tool_dir / "index.json"
    index = json.loads(index_path.read_text()) if index_path.exists() else {"releases": []}
    notes = args.notes + (" [physics]" if args.physics else "")
    index["releases"] = [r for r in index["releases"] if r.get("version") != args.version]
    index["releases"].insert(0, {
        "version": args.version,
        "file": name,
        "sha256": sha256(final),
        "date": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "notes": notes.strip(),
    })
    write_atomic(index_path, json.dumps(index, indent=2).encode())
    print(f"published {args.tool} {args.version} -> {final}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
