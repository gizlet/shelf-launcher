#!/usr/bin/env python3
"""Packs a handheld build as DIST/<id>-<version>-<target>-<tier>.gzl.

    pack.py ROOT STAGE DIST

ROOT holds gizlet.toml; STAGE holds the files to ship (bin/..., assets/..., licenses/...).
Copies gizlet.toml's `icon` into the package root as `icon.png`, writes manifest.json
with `"icon": "icon.png"`, `permissions`, and device-facing metadata, plus CHECKSUMS
(SHA-256 of every other file). Requires Python 3.11+ (tomllib).
"""

import hashlib
import json
import os
import sys
import tomllib
import zipfile
from pathlib import Path

COPIED = (
    "names",
    "description",
    "descriptions",
    "color",
    "category",
    "platform",
    "background",
    "permissions",
)


def main(root: Path, stage: Path, dist: Path) -> Path:
    spec = tomllib.loads((root / "gizlet.toml").read_text(encoding="utf-8"))
    package = spec["packages"][0]
    needs_schema3 = "platform" in spec or any(
        k in package for k in ("runner", "runtimes", "args", "payload", "mount_names")
    )
    manifest = {
        "schema": 3 if needs_schema3 else 1,
        "id": spec["id"],
        "name": spec["name"],
        "version": spec["version"],
        "runtime": spec.get("runtime", 1),
        "target": package["target"],
        "tier": package["tier"],
        "entry": package["entry"],
    }
    if needs_schema3:
        manifest["kind"] = spec.get("kind", "app")
    manifest.update({key: spec[key] for key in COPIED if spec.get(key)})

    if not (stage / package["entry"]).is_file():
        sys.exit(f"pack.py: {package['entry']} is not in {stage}")

    files = {
        path.relative_to(stage).as_posix(): path
        for path in sorted(stage.rglob("*"))
        if path.is_file()
    }
    data = {name: path.read_bytes() for name, path in files.items()}

    # Copy gizlet.toml's icon into the package root so Gizlet OS renders it on the Launcher.
    icon_rel = spec.get("icon")
    if icon_rel:
        icon_src = root / icon_rel
        if not icon_src.is_file():
            sys.exit(f"pack.py: icon {icon_rel} not found under {root}")
        icon_dest = f"icon{icon_src.suffix.lower() or '.png'}"
        manifest["icon"] = icon_dest
        data[icon_dest] = icon_src.read_bytes()
        files.pop(icon_dest, None)

    data["manifest.json"] = (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    checksums = "".join(
        f"{hashlib.sha256(body).hexdigest()}  {name}\n"
        for name, body in sorted(data.items())
    )
    data["CHECKSUMS"] = checksums.encode("utf-8")

    dist.mkdir(parents=True, exist_ok=True)
    out = dist / f"{spec['id']}-{spec['version']}-{package['target']}-{package['tier']}.gzl"
    payload_names = sorted(name for name in data if name not in ("manifest.json", "CHECKSUMS"))
    with zipfile.ZipFile(out, "w") as archive:
        for name in ["manifest.json", "CHECKSUMS", *payload_names]:
            info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            info.create_system = 3
            executable = name in files and os.access(files[name], os.X_OK)
            info.external_attr = (0o100755 if executable else 0o100644) << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data[name])
    return out


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("usage: pack.py ROOT STAGE DIST")
    print(main(*(Path(arg) for arg in sys.argv[1:])))
