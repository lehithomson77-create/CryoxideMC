#!/usr/bin/env python3
"""Prints the licences of every Rust library the app's static library
(cryoxide-horizon, with Horizon) is built from, for Licences in the app. Run in
the patched Horizon checkout after `cargo fetch`; CI does this before
generating the Xcode project.

    (cd hz && python3 ../scripts/licences.py) > app/Resources/Licenses/third-party.txt

Pass a saved `cargo metadata` JSON file as the first argument to use it instead
of running cargo."""
import hashlib
import json
import os
import subprocess
import sys

ROOT = "cryoxide-horizon"
NAMES = ("license", "licence", "copying", "notice", "unlicense", "copyright")


def metadata():
    if len(sys.argv) > 1:
        with open(sys.argv[1], encoding="utf-8") as f:
            return json.load(f)
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", "aarch64-apple-ios"],
        check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def closure(meta):
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == ROOT)
    seen, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            kinds = [k.get("kind") for k in dep.get("dep_kinds", [])]
            if not kinds or any(k in (None, "normal") for k in kinds):
                stack.append(dep["pkg"])
    seen.discard(root)
    return sorted((packages[i] for i in seen), key=lambda p: (p["name"].lower(), p["version"]))


def licence_files(pkg):
    folder = os.path.dirname(pkg["manifest_path"])
    files = []
    try:
        names = sorted(os.listdir(folder))
    except OSError:
        return files
    for name in names:
        path = os.path.join(folder, name)
        if os.path.isfile(path) and name.lower().startswith(NAMES):
            files.append(path)
    if pkg.get("license_file"):
        extra = os.path.join(folder, pkg["license_file"])
        if os.path.isfile(extra) and extra not in files:
            files.append(extra)
    return files


def main():
    pkgs = closure(metadata())
    print("CryoxideMC (with the Horizon game engine) is built with these Rust libraries. Each keeps its own licence.")
    print(f"{len(pkgs)} libraries.\n")
    for p in pkgs:
        print(f"  {p['name']} {p['version']}: {p.get('license') or 'see its licence file'}")
    print()
    shown = {}
    for p in pkgs:
        print("=" * 72)
        print(f"{p['name']} {p['version']}")
        if p.get("repository"):
            print(p["repository"])
        print(f"Licence: {p.get('license') or 'see below'}")
        print("=" * 72)
        files = licence_files(p)
        if not files:
            print("(No licence file in the published package; see the licence named above.)\n")
            continue
        for path in files:
            with open(path, encoding="utf-8", errors="replace") as f:
                text = f.read().strip()
            key = hashlib.sha256(text.encode()).hexdigest()
            name = os.path.basename(path)
            if key in shown:
                print(f"{name}: same text as {shown[key]}.\n")
                continue
            shown[key] = f"{name} of {p['name']} {p['version']}"
            print(f"--- {name} ---\n{text}\n")


if __name__ == "__main__":
    main()
