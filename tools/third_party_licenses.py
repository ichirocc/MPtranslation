"""Write the licence texts of the Rust crates built into MagiTranslator.exe.

Usage: python tools/third_party_licenses.py OUT.txt
Runs `cargo metadata` for app-rs (Windows target) and copies each crate's
LICENSE / COPYING / NOTICE files, so the installer carries the notices that
MIT, Apache-2.0, Zlib, Unicode-3.0 and BSD licences ask for.
"""
import json
import os
import subprocess
import sys

NAMES = ("license", "licence", "copying", "notice", "unlicense", "copyright")


def main(out):
    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked",
        "--manifest-path", "app-rs/Cargo.toml",
        "--filter-platform", "x86_64-pc-windows-msvc",
    ]))
    used = {n["id"] for n in meta["resolve"]["nodes"]}
    pkgs = sorted((p for p in meta["packages"] if p["id"] in used and p["source"]),
                  key=lambda p: (p["name"], p["version"]))
    parts = ["Rust crates built into MagiTranslator.exe (from crates.io)\n"
             "MagiTranslator.exe に組み込んだ Rust のライブラリと、その利用条件の本文です。\n"]
    missing = []
    for p in pkgs:
        root = os.path.dirname(p["manifest_path"])
        files = sorted(f for f in os.listdir(root)
                       if f.lower().startswith(NAMES) and os.path.isfile(os.path.join(root, f)))
        parts.append("=" * 72 + f"\n{p['name']} {p['version']}  ({p.get('license') or p.get('license_file')})\n"
                     + (p.get("repository") or "") + "\n" + "=" * 72)
        if not files:
            missing.append(p["name"])
            parts.append(f"(no licence file in the package; licence: {p.get('license')}. "
                         "Standard text: https://spdx.org/licenses/)\n")
        for f in files:
            with open(os.path.join(root, f), encoding="utf-8", errors="replace") as fh:
                parts.append(f"--- {f} ---\n" + fh.read().strip() + "\n")
    with open(out, "w", encoding="utf-8", newline="\r\n") as fh:
        fh.write("\n".join(parts))
    print(f"{len(pkgs)} crates, {len(missing)} without a licence file: {', '.join(missing)}")


if __name__ == "__main__":
    main(sys.argv[1])
