"""Writes src-tauri/licenses/THIRD_PARTY_LICENSES.txt: the licence texts of every
Rust crate and npm package that ships in the Windows app. Run it after changing
dependencies: python scripts/third-party.py"""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TAURI = ROOT / "src-tauri"
TARGET = "x86_64-pc-windows-msvc"
NAMES = ("license", "licence", "copying", "notice", "copyright", "unlicense")


def run(*args):
    return subprocess.run(args, cwd=TAURI, capture_output=True, check=True, encoding="utf-8").stdout


seen = {}


def texts(folder):
    found = []
    for p in sorted(folder.iterdir()):
        if p.is_file() and p.name.lower().startswith(NAMES):
            text = "\n".join(line.rstrip() for line in p.read_text("utf-8", "replace").strip().splitlines())
            first = seen.setdefault(text, f"{folder.name}/{p.name}")
            here = f"{folder.name}/{p.name}"
            found.append(f"[{here}]\n\n{text}" if first == here else f"[{here}] Same text as [{first}] above.")
    return found


shipped = {
    tuple(line.split()[:2])
    for line in run("cargo", "tree", "--target", TARGET, "-e", "normal", "--prefix", "none").splitlines()
    if line.strip()
}
packages = json.loads(run("cargo", "metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]
parts = []
for p in sorted(packages, key=lambda p: (p["name"], p["version"])):
    if p["name"] == "saysee" or (p["name"], "v" + p["version"]) not in shipped:
        continue
    folder = Path(p["manifest_path"]).parent
    found = texts(folder)
    if p["name"] == "whisper-rs-sys":
        found += texts(folder / "whisper.cpp")
    head = f"{p['name']} {p['version']} ({p['license'] or 'see text'})\n{p['repository'] or ''}\n"
    by = ", ".join(p["authors"])
    parts.append(head + ("\n" + "\n\n".join(found) if found else f"Authors: {by or 'see repository'}\n"))
for name in ("react", "react-dom", "scheduler", "@tauri-apps/api"):
    hits = [*ROOT.glob(f"node_modules/{name}"), *ROOT.glob(f"node_modules/.pnpm/*/node_modules/{name}")]
    folder = hits[0].resolve()
    info = json.loads((folder / "package.json").read_text("utf-8"))
    parts.append(f"{name} {info['version']} ({info['license']})\n\n" + "\n\n".join(texts(folder)))

out = TAURI / "licenses" / "THIRD_PARTY_LICENSES.txt"
out.parent.mkdir(exist_ok=True)
rule = "\n\n" + "=" * 78 + "\n\n"
out.write_text(rule.join(["Software included in Saysee", *parts]) + "\n", "utf-8", newline="\n")
print(len(parts), "packages,", out.stat().st_size, "bytes")
