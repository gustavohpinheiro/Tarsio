#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""libmpv for the macOS package, from Homebrew bottles pinned by version and SHA-256.

    python macos_libmpv.py lock             # refresh the lock file to today's formulae
    python macos_libmpv.py fetch <folder>   # download, verify and collect libmpv and its libraries

Apple Silicon only: Homebrew publishes no Intel bottles of the current mpv. On macOS `fetch` also
rewrites the load paths and signs ad hoc; elsewhere it only collects, which checks the lock file.
"""
from __future__ import annotations

import hashlib
import json
import posixpath
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

APP = Path(__file__).resolve().parents[1]
LOCK = APP / "macos-libmpv.lock.json"
TAG = "arm64_sequoia"  # oldest system the bottles exist for: macOS 15
NOT_LINKED = {"yt-dlp"}  # a program mpv can call, not a library


def request(url: str, headers: dict[str, str] | None = None) -> bytes:
    query = urllib.request.Request(url, headers={"User-Agent": "libmpv-fetch", **(headers or {})})
    with urllib.request.urlopen(query, timeout=120) as response:
        return response.read()


def lock() -> None:
    formulae: dict[str, dict] = {}
    queue = ["mpv"]
    while queue:
        name = queue.pop()
        if name in formulae or name in NOT_LINKED:
            continue
        data = json.loads(request(f"https://formulae.brew.sh/api/formula/{name}.json"))
        files = data["bottle"]["stable"]["files"]
        bottle = files.get(TAG) or files.get("all")
        if bottle is None:
            raise SystemExit(f"{name}: no {TAG} bottle")
        formulae[data["name"]] = {
            "version": data["versions"]["stable"],
            "revision": data["revision"],
            "url": bottle["url"],
            "sha256": bottle["sha256"],
        }
        queue.extend(data["dependencies"])
    LOCK.write_text(json.dumps({"tag": TAG, "formulae": dict(sorted(formulae.items()))}, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(formulae)} formulae")


def dependencies(binary: bytes) -> list[str]:
    """Load paths of the libraries a thin 64 bit Mach-O file links to."""
    if binary[:4] != b"\xcf\xfa\xed\xfe":
        raise SystemExit("not a 64 bit Mach-O file")
    count = struct.unpack_from("<I", binary, 16)[0]
    offset, found = 32, []
    for _ in range(count):
        command, size = struct.unpack_from("<II", binary, offset)
        # LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB
        if command in (0x0C, 0x80000018, 0x8000001F):
            start = offset + struct.unpack_from("<I", binary, offset + 8)[0]
            found.append(binary[start:binary.index(b"\0", start)].decode())
        offset += size
    return found


class Bottles:
    """The libraries inside the downloaded bottles, by file name."""

    def __init__(self) -> None:
        self.files: dict[str, tuple[tarfile.TarFile, str]] = {}

    def add(self, path: Path) -> None:
        archive = tarfile.open(path)
        for member in archive.getmembers():
            name = posixpath.basename(member.name)
            if (member.isfile() or member.issym() or member.islnk()) and (name.endswith(".dylib") or name == "Python"):
                self.files.setdefault(name, (archive, member.name))

    def read(self, name: str) -> bytes:
        archive, member_name = self.files[name]
        member = archive.getmember(member_name)
        while member.issym() or member.islnk():
            target = member.linkname
            if member.issym():
                target = posixpath.normpath(posixpath.join(posixpath.dirname(member.name), target))
            try:
                member = archive.getmember(target)
            except KeyError:
                return self.read_other(posixpath.basename(member.linkname), name)
        return archive.extractfile(member).read()

    def read_other(self, target: str, name: str) -> bytes:
        if target == name or target not in self.files:
            raise SystemExit(f"broken link for {name}")
        return self.read(target)


def fetch(out: Path) -> None:
    data = json.loads(LOCK.read_text(encoding="utf-8"))
    cache = Path(tempfile.gettempdir()) / "macos-libmpv"
    cache.mkdir(parents=True, exist_ok=True)
    bottles = Bottles()
    for name, formula in data["formulae"].items():
        target = cache / f"{formula['sha256']}.tar.gz"
        if not target.is_file():
            # ghcr.io serves public blobs to the anonymous token
            target.write_bytes(request(formula["url"], {"Authorization": "Bearer QQ=="}))
        if hashlib.sha256(target.read_bytes()).hexdigest() != formula["sha256"]:
            target.unlink()
            raise SystemExit(f"SHA-256 mismatch: {name}")
        bottles.add(target)
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    links: dict[str, list[tuple[str, str]]] = {}
    queue = ["libmpv.2.dylib"]
    while queue:
        name = queue.pop()
        if name in links:
            continue
        binary = bottles.read(name)
        (out / name).write_bytes(binary)
        links[name] = []
        for path in dependencies(binary):
            if path.startswith(("/usr/lib/", "/System/")):
                continue
            library = posixpath.basename(path)
            if library == name:
                continue
            if library not in bottles.files:
                raise SystemExit(f"{name} needs {path}, which no pinned bottle has")
            links[name].append((path, library))
            queue.append(library)
    if sys.platform == "darwin":
        for name, needed in links.items():
            target = str(out / name)
            (out / name).chmod(0o755)
            changes = [item for path, library in needed for item in ("-change", path, f"@loader_path/{library}")]
            subprocess.run(["install_name_tool", "-id", f"@rpath/{name}", *changes, target], check=True)
            # changing a library drops its signature; arm64 refuses to load unsigned code
            subprocess.run(["codesign", "--force", "--sign", "-", target], check=True)
        frameworks = [f"vendor/macos/{name}" for name in sorted(links)]
        config = {"bundle": {"macOS": {"frameworks": frameworks}}}
        (out.parent / "tauri.frameworks.json").write_text(json.dumps(config), encoding="utf-8")
    print(f"{len(links)} libraries in {out}")


if __name__ == "__main__":
    if sys.argv[1:] == ["lock"]:
        lock()
    elif len(sys.argv) == 3 and sys.argv[1] == "fetch":
        fetch(Path(sys.argv[2]).resolve())
    else:
        raise SystemExit(__doc__)
