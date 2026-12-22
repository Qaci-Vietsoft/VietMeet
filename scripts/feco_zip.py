#!/usr/bin/env python3
"""Build and check the portable V-Launcher (V-Eco store) zip packages.

  feco_zip.py pack  --root <dir> --out <zip>
  feco_zip.py check --zip <zip> --platform <os-arch> [--manifest integrations/f-eco/f-app.toml]

`pack` zips the contents of <dir> with the files at the zip root, '/' separators and the
executable bits kept (zipfile, so it behaves the same on every runner).
`check` lists the zip and fails unless the `entry` that f-app.toml declares for the platform
is a file in the zip, spelled exactly, safe for V-Launcher, and a real executable for that OS;
it also checks that the manifest version equals the desktop crate version.
Run it with `python -I`.
"""
import argparse
import os
import re
import stat
import sys
import tomllib
import zipfile

SAFE_ENTRY = re.compile(r"[A-Za-z0-9._/-]+")  # no spaces, & ^ % ( )
MAGIC = {
    "windows": (b"MZ",),
    "linux": (b"\x7fELF",),
    "macos": (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xfe\xed\xfa\xcf"),
}


def pack(root: str, out: str) -> None:
    names = []
    for base, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            path = os.path.join(base, f)
            names.append((os.path.relpath(path, root).replace(os.sep, "/"), path))
    if not names:
        sys.exit(f"nothing to pack in {root}")
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for name, path in names:
            info = zipfile.ZipInfo.from_file(path, name)
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, open(path, "rb").read())
    print(f"packed {len(names)} files into {out}")


def key(name: str) -> str:
    parts = [p.rstrip(". ").lower() for p in re.split(r"[/\\]", name) if p not in ("", ".")]
    return "/".join(parts)


def check(zip_path: str, platform: str, manifest_path: str) -> None:
    os_name, arch = platform.split("-", 1)
    manifest = tomllib.load(open(manifest_path, "rb"))
    errors = []
    root = os.path.dirname(os.path.abspath(manifest_path))
    cargo = tomllib.load(open(os.path.join(root, "../../Cargo.toml"), "rb"))
    crate_version = cargo["workspace"]["package"]["version"]
    if manifest.get("version") != crate_version:
        errors.append(f"f-app.toml version {manifest.get('version')!r} != crate version {crate_version!r}")
    entries = [p["entry"] for p in manifest.get("platforms", []) if p.get("os") == os_name and p.get("arch") == arch]
    if len(entries) != 1:
        sys.exit(f"f-app.toml must declare {platform} exactly once")
    entry = entries[0]
    if not SAFE_ENTRY.fullmatch(entry) or any(p == "" or p.startswith(".") or p.endswith(".") for p in entry.split("/")):
        errors.append(f"entry {entry!r} is not a safe relative path")
    with zipfile.ZipFile(zip_path) as z:
        infos = z.infolist()
        for i in infos:
            print(f"{i.file_size:>10}  {i.filename}")
        names = [i.filename for i in infos]
        for n in names:
            if n.startswith("/") or "\\" in n or ".." in n.split("/"):
                errors.append(f"unsafe path in zip: {n!r}")
        seen = {}
        for n in names:
            if seen.setdefault(key(n), n) != n:
                errors.append(f"names collide on case-insensitive disks: {seen[key(n)]!r} and {n!r}")
        match = [i for i in infos if i.filename == entry]
        if not match:
            errors.append(f"entry {entry!r} is not in {zip_path}")
        else:
            head = z.read(entry)[:4]
            if not any(head.startswith(m) for m in MAGIC[os_name]):
                errors.append(f"entry {entry!r} is not a {os_name} executable (starts with {head!r})")
            mode = match[0].external_attr >> 16
            if os_name != "windows" and not mode & stat.S_IXUSR:
                errors.append(f"entry {entry!r} lacks the executable bit")
        if not any(n.upper().startswith("LICENSES/") for n in names):
            errors.append("no LICENSES/ folder in the zip")
    if errors:
        sys.exit("\n".join("error: " + e for e in errors))
    print(f"ok: {platform} entry {entry!r} is in {zip_path}; version {crate_version}")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("pack")
    p.add_argument("--root", required=True)
    p.add_argument("--out", required=True)
    c = sub.add_parser("check")
    c.add_argument("--zip", required=True)
    c.add_argument("--platform", required=True)
    c.add_argument("--manifest", default="integrations/f-eco/f-app.toml")
    a = ap.parse_args()
    pack(a.root, a.out) if a.cmd == "pack" else check(a.zip, a.platform, a.manifest)
