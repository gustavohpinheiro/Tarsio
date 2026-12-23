#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
"""Corresponding source of the Windows `libmpv-2.dll` (GPL section 6).

    python libmpv_sources.py lock   <build-log> [<cache>]   # once per libmpv update: writes the lock file
    python libmpv_sources.py bundle <folder>    [<cache>]   # downloads everything into <folder>

`amf-headers` and `angle-headers` carry only the headers and licence, the part that is compiled in;
`subrandr` comes with its Rust crates (needs cargo).

`lock` needs the log of the x86_64 job of the build (GitHub Actions of the builder, public while it
is kept). `bundle` needs only git and the network: each source is fetched by commit id, which git
verifies, and `SHA256SUMS.txt` covers the files produced. Attach the folder to the release.
"""
from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

APP = Path(__file__).resolve().parents[1]
LOCK = APP / "libmpv-sources.lock.json"

# the build this lock describes; keep in step with scripts/fetch-libmpv.mjs
PACKAGE = {
    "file": "mpv-dev-x86_64-20261210-git-afd386480c.7z",
    "url": "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z",
    "sha256": "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5",
}
BUILDER = {
    "git": "https://github.com/shinchiro/mpv-winbuild-cmake.git",
    "commit": "75033c1e5b207aee88d0c44a5839331ba64dfb5d",
    "run": "https://github.com/shinchiro/mpv-winbuild-cmake/actions/runs/48435676886",
    "time": "2026-12-10T00:10:00Z",
}
NAMED_IN_FILES = {"mpv": "afd386480c", "ffmpeg": "a08586ab6"}
ESTIMATE = "best estimate: head of the branch when the build ran"
# components written in Rust: their crates come from crates.io at build time, as their Cargo.lock says
RUST = {"subrandr"}
# only their headers take part in the build; the rest of these repositories is large binaries
HEADERS_ONLY = {"amf-headers": ["LICENSE.txt", "amf/public/include"], "angle-headers": ["LICENSE", "include"]}
# chosen by cmake variables in the recipes
EXTRA = ["x265", "davs2", "uavs3d"]


def run(*args: str, cwd: Path | None = None) -> str:
    return subprocess.run(args, cwd=cwd, check=True, capture_output=True, text=True, encoding="utf-8", errors="replace").stdout.strip()


def sha256(path: Path, algorithm: str = "sha256") -> str:
    digest = hashlib.new(algorithm)
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def download(url: str, target: Path) -> None:
    """Downloads to a temporary name: an interrupted transfer leaves nothing behind."""
    if target.is_file():
        return
    request = urllib.request.Request(url, headers={"User-Agent": "source-bundle"})
    partial = target.with_name(target.name + ".partial")
    try:
        with urllib.request.urlopen(request, timeout=120) as response, partial.open("wb") as handle:
            shutil.copyfileobj(response, handle)
            expected = response.headers.get("Content-Length")
        if expected is not None and partial.stat().st_size != int(expected):
            raise OSError(f"incomplete download of {target.name}")
        partial.replace(target)
    finally:
        partial.unlink(missing_ok=True)


def recipe(packages: Path, name: str) -> dict | None:
    """Dependencies and source of one `packages/<name>.cmake`."""
    path = packages / f"{name}.cmake"
    if not path.is_file():
        return None
    text = path.read_text(encoding="utf-8")
    found = re.search(r"ExternalProject_Add\(\s*" + re.escape(name) + r"\b(.*?)\n\)", text, re.S)
    body = found.group(1) if found else ""
    depends = re.search(r"\n\s*DEPENDS\b(.*?)(?=\n\s*[A-Z_]{3,}\b)", body, re.S)

    def field(key: str) -> str | None:
        match = re.search(r"\n\s*" + key + r"[ \t]+([^\n]+)", body)
        return match.group(1).strip() if match else None

    return {
        "depends": [d for d in (depends.group(1).split() if depends else []) if not d.startswith("$")],
        "git": field("GIT_REPOSITORY"),
        "branch": field("GIT_TAG"),
        "url": field("URL"),
        "hash": field("URL_HASH"),
        "submodules": field("GIT_SUBMODULES"),
    }


def closure(packages: Path) -> list[str]:
    seen: list[str] = []

    def walk(name: str) -> None:
        if name in seen:
            return
        seen.append(name)
        for dependency in (recipe(packages, name) or {}).get("depends", []):
            walk(dependency)

    for root in ["mpv", *EXTRA]:
        walk(root)
    return seen


def log_updates(log: str) -> dict[tuple[str, str], str]:
    """(repository, branch) -> new head, from the `git fetch` output of the build."""
    updates: dict[tuple[str, str], str] = {}
    repository = ""
    for line in log.splitlines():
        start = re.search(r"From (https://\S+)", line)
        if start:
            repository = start.group(1).removesuffix(".git").lower()
        update = re.search(r"\b[0-9a-f]{7,}\.\.\.?([0-9a-f]{7,})\s+(\S+)\s+->", line)
        if update and repository:
            updates[(repository, update.group(2))] = update.group(1)
    return updates


def history(url: str, branch: str | None, cache: Path) -> tuple[Path, str]:
    """A bare clone without trees, and the branch in it."""
    folder = cache / "history" / hashlib.sha256(f"{url}#{branch}".encode()).hexdigest()[:16]
    if not (folder / "HEAD").is_file():
        shutil.rmtree(folder, ignore_errors=True)
        extra = ["--branch", branch] if branch else []
        run("git", "clone", "--quiet", "--bare", "--filter=tree:0", "--single-branch", "--no-tags", *extra, url, str(folder))
    return folder, run("git", "symbolic-ref", "HEAD", cwd=folder)


def lock(log: Path, cache: Path) -> None:
    builder = cache / "builder"
    if not builder.is_dir():
        fetch_commit(BUILDER["git"], BUILDER["commit"], builder)
        run("git", "checkout", "--quiet", "FETCH_HEAD", cwd=builder)
    packages = builder / "packages"
    updates = log_updates(log.read_text(encoding="utf-8", errors="replace"))
    components = []
    for name in closure(packages):
        data = recipe(packages, name)
        if data is None or not (data["git"] or data["url"]):
            print(f"no source of its own: {name}", file=sys.stderr)
            continue
        if data["url"]:
            algorithm, value = data["hash"].split("=")
            components.append({"name": name, "url": data["url"], "hash": f"{algorithm.lower()}:{value.lower()}"})
            continue
        url = data["git"]
        branch = data["branch"] if data["branch"] not in (None, '""') else None
        folder, ref = history(url, branch, cache)
        short = ref.rsplit("/", 1)[-1]
        if name in NAMED_IN_FILES:
            commit, how = NAMED_IN_FILES[name], "named by the build files"
        elif (url.removesuffix(".git").lower(), short) in updates:
            commit, how = updates[(url.removesuffix(".git").lower(), short)], "build log"
        else:
            commit = run("git", "rev-list", "-1", f"--before={BUILDER['time']}", ref, cwd=folder)
            how = ESTIMATE
        commit = run("git", "rev-parse", f"{commit}^{{commit}}", cwd=folder)
        print(f"{name} {commit[:12]} {how}", file=sys.stderr)
        entry = {"name": name, "git": url, "branch": short, "commit": commit, "how": how}
        if data["submodules"] is not None:
            entry["submodules"] = data["submodules"].strip('"').split()
        components.append(entry)
    LOCK.write_text(json.dumps({"package": PACKAGE, "builder": BUILDER, "components": components}, indent=2) + "\n", encoding="utf-8", newline="\n")


def remove(folder: Path) -> None:
    """Deletes a clone; git marks its objects read only, which Windows refuses to delete."""

    def writable(function, path, _error) -> None:
        os.chmod(path, stat.S_IWRITE)
        function(path)

    if folder.exists():
        shutil.rmtree(folder, onerror=writable)


def fetch_commit(url: str, commit: str, folder: Path) -> None:
    """Fetches `commit`, which git verifies by its id. Nothing is checked out."""
    remove(folder)
    folder.mkdir(parents=True)
    run("git", "init", "--quiet", cwd=folder)
    run("git", "config", "core.autocrlf", "false", cwd=folder)
    run("git", "config", "core.longpaths", "true", cwd=folder)
    run("git", "remote", "add", "origin", url, cwd=folder)
    run("git", "fetch", "--quiet", "--depth", "1", "origin", commit, cwd=folder)


def archive(folder: Path, prefix: str, target: Path, paths: list[str] = []) -> None:
    """The files of the fetched commit, straight from the repository."""
    # the whole source, whatever the repository excludes from its own archives
    (folder / ".git" / "info").mkdir(exist_ok=True)
    (folder / ".git" / "info" / "attributes").write_text("* -export-ignore -export-subst\n", encoding="utf-8")
    partial = target.with_name(target.name + ".partial")
    run("git", "archive", "--format=tar.gz", f"--prefix={prefix}/", "-o", str(partial), "FETCH_HEAD", *paths, cwd=folder)
    partial.replace(target)


def submodule_archives(folder: Path, name: str, wanted: list[str] | None, out: Path) -> None:
    """One archive per submodule (`None` = all of them, the default of the builder)."""
    listed = subprocess.run(["git", "cat-file", "-e", "FETCH_HEAD:.gitmodules"], cwd=folder, capture_output=True)
    if wanted == [] or listed.returncode != 0:
        return
    run("git", "checkout", "--quiet", "FETCH_HEAD", cwd=folder)
    run("git", "submodule", "update", "--quiet", "--init", "--recursive", "--depth", "1", *(["--", *wanted] if wanted else []), cwd=folder)
    paths = run("git", "submodule", "foreach", "--quiet", "--recursive", 'echo "$displaypath"', cwd=folder)
    for path in paths.splitlines():
        module = folder / path
        label = path.replace("/", "_")
        target = out / f"{name}--submodule-{label}-{run('git', 'rev-parse', 'HEAD', cwd=module)[:12]}.tar.gz"
        partial = target.with_name(target.name + ".partial")
        run("git", "archive", "--format=tar.gz", f"--prefix={path}/", "-o", str(partial), "HEAD", cwd=module)
        partial.replace(target)


def vendor_crates(tree: Path, label: str, out: Path) -> None:
    """The crates the Rust component was built with (`cargo vendor`, pinned by its `Cargo.lock`)."""
    run("git", "checkout", "--quiet", "FETCH_HEAD", cwd=tree)
    run("cargo", "vendor", "--locked", "--versioned-dirs", "vendor", cwd=tree)
    target = out / f"{label}--rust-crates.tar.gz"
    partial = target.with_name(target.name + ".partial")
    with tarfile.open(partial, "w:gz", compresslevel=6) as archive:
        archive.add(tree / "vendor", arcname=f"{label}-vendor")
    partial.replace(target)


def bundle(out: Path, cache: Path) -> int:
    data = json.loads(LOCK.read_text(encoding="utf-8"))
    out.mkdir(parents=True, exist_ok=True)
    package = out / data["package"]["file"]
    download(data["package"]["url"], package)
    if sha256(package) != data["package"]["sha256"]:
        raise SystemExit(f"SHA-256 mismatch: {package.name}")
    builder = {"name": "mpv-winbuild-cmake", "git": data["builder"]["git"], "commit": data["builder"]["commit"]}
    failures = []
    for item in [builder, *data["components"]]:
        try:
            if "url" in item:
                target = out / f"{item['name']}--{item['url'].rsplit('/', 1)[-1]}"
                download(item["url"], target)
                algorithm, value = item["hash"].split(":")
                if sha256(target, algorithm) != value:
                    target.unlink()
                    raise SystemExit("hash mismatch")
                continue
            label = f"{item['name']}-{item['commit'][:12]}"
            target = out / f"{label}.tar.gz"
            done = out / ".done" / label
            if target.is_file() and done.is_file():
                continue
            tree = cache / "trees" / label
            fetch_commit(item["git"], item["commit"], tree)
            archive(tree, label, target, HEADERS_ONLY.get(item["name"], []))
            submodule_archives(tree, item["name"], item.get("submodules"), out)
            if item["name"] in RUST:
                vendor_crates(tree, label, out)
            done.parent.mkdir(parents=True, exist_ok=True)
            done.touch()
            remove(tree)
            print(target.name, file=sys.stderr)
        except (subprocess.CalledProcessError, OSError, SystemExit) as error:
            failures.append(f"{item['name']}: {getattr(error, 'stderr', None) or error}")
    shutil.copyfile(LOCK, out / LOCK.name)
    files = sorted(p for p in out.iterdir() if p.is_file() and p.name != "SHA256SUMS.txt" and p.suffix != ".partial")
    (out / "SHA256SUMS.txt").write_text("".join(f"{sha256(p)}  {p.name}\n" for p in files), encoding="utf-8", newline="\n")
    for failure in failures:
        print(f"FAILED {failure}", file=sys.stderr)
    print(f"{len(files)} files in {out}; {len(failures)} failed")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if len(argv) not in (2, 3) or argv[0] not in ("lock", "bundle"):
        print(__doc__, file=sys.stderr)
        return 2
    cache = Path(argv[2]) if len(argv) == 3 else Path(tempfile.gettempdir()) / "libmpv-sources"
    cache.mkdir(parents=True, exist_ok=True)
    if argv[0] == "lock":
        lock(Path(argv[1]).resolve(), cache.resolve())
        return 0
    return bundle(Path(argv[1]).resolve(), cache.resolve())


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
