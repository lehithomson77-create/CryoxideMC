#!/usr/bin/env python3
"""CryoxideMC: downloads the Minecraft version Horizon pins straight from Mojang's servers, in
the official launcher's folder layout, the same way the app does on the phone (Setup.swift):

    versions/<v>/<v>.json, versions/<v>/<v>.jar, libraries/..., assets/indexes, assets/objects,
    server.jar

CI uses it to compile Horizon's exporters (their classes are Horizon's; Mojang's files are not
shipped). Usage: mojang.py --lock hz/research-lock.json --out mc

Copyright (C) 2026 Frost Studios. GNU AGPL v3 or later.
"""
import argparse
import concurrent.futures
import hashlib
import json
import os
import sys
import urllib.request

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"


def fetch(url):
    with urllib.request.urlopen(url, timeout=120) as reply:
        return reply.read()


def sha1(data):
    return hashlib.sha1(data).hexdigest()


def save(url, path, checksum=None, size=None):
    if os.path.isfile(path):
        with open(path, "rb") as f:
            data = f.read()
        if (checksum is None or sha1(data) == checksum) and (size is None or len(data) == size):
            return
    for attempt in range(4):
        data = fetch(url)
        if checksum is None or sha1(data) == checksum:
            break
    else:
        raise SystemExit(f"{url}: checksum mismatch")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".part", "wb") as f:
        f.write(data)
    os.replace(path + ".part", path)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--lock", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    lock = json.load(open(args.lock))["minecraft"]
    version = lock["version"]
    out = args.out

    # The version JSON Horizon pins, from Mojang's own package store: Mojang republishes a
    # version's JSON now and then (new translations), and the preparer accepts only some.
    manifest_path = os.path.join(out, "versions", version, f"{version}.json")
    pinned = lock["manifest_sha1"]
    try:
        save(f"https://piston-meta.mojang.com/v1/packages/{pinned}/{version}.json",
             manifest_path, pinned)
    except Exception as error:
        print(f"warning: the pinned {version} JSON didn't download ({error}); using Mojang's listing",
              file=sys.stderr)
        listing = json.loads(fetch(MANIFEST))
        entry = next(v for v in listing["versions"] if v["id"] == version)
        save(entry["url"], manifest_path, entry["sha1"])
    manifest = json.load(open(manifest_path))

    downloads = manifest["downloads"]
    save(downloads["client"]["url"], os.path.join(out, "versions", version, f"{version}.jar"),
         lock["client_sha1"])
    save(downloads["server"]["url"], os.path.join(out, "server.jar"), lock["server_sha1"])

    jobs = []
    for library in manifest.get("libraries", []):
        artifact = library.get("downloads", {}).get("artifact")
        if artifact and artifact.get("url"):
            jobs.append((artifact["url"], os.path.join(out, "libraries", artifact["path"]),
                         artifact.get("sha1"), artifact.get("size")))
    index_info = manifest["assetIndex"]
    index_path = os.path.join(out, "assets", "indexes", f"{index_info['id']}.json")
    save(index_info["url"], index_path, index_info["sha1"])
    for name, obj in json.load(open(index_path))["objects"].items():
        h = obj["hash"]
        jobs.append((f"https://resources.download.minecraft.net/{h[:2]}/{h}",
                     os.path.join(out, "assets", "objects", h[:2], h), h, obj.get("size")))

    with concurrent.futures.ThreadPoolExecutor(16) as pool:
        for future in concurrent.futures.as_completed(
                [pool.submit(save, *job) for job in jobs]):
            future.result()
    print(f"Downloaded Minecraft {version}: {len(jobs)} libraries and assets into {out}")


if __name__ == "__main__":
    main()
