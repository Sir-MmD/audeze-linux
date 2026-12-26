#!/usr/bin/env python3
"""Writes third-party-licenses.txt, which the program carries inside it.

Run it again whenever Cargo.lock changes. With --check it only compares.
"""
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "third-party-licenses.txt"
TARGET = "x86_64-unknown-linux-gnu"
TEXTS = re.compile(r"(licen[sc]e|copying|notice|copyright|unlicense)", re.IGNORECASE)


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    return subprocess.run(command, cwd=HERE, check=True, stdout=subprocess.PIPE, text=True).stdout


tree = cargo("tree", "-p", "audeze-app", "-e", "normal", "--target", TARGET, "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines()}
packages = json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]
packages = sorted(
    (p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used),
    key=lambda p: (p["name"], p["version"]),
)

lines = [
    "The program contains these libraries. Where there is a choice of licences, any of them",
    "may be used; for Slint it is GPL-3.0. The texts that came with the libraries follow the",
    "list. A library that came without one is under the licence named here.",
    "",
]
texts = {}
for package in packages:
    name = f"{package['name']} {package['version']}"
    authors = ", ".join(re.sub(r"\s*<[^>]*>", "", author) for author in package["authors"])
    parts = [name, package["license"] or "see its text", authors, package["repository"] or ""]
    lines.append(" | ".join(part for part in parts if part))
    folder = pathlib.Path(package["manifest_path"]).parent
    for path in sorted(folder.iterdir()):
        if path.is_file() and TEXTS.match(path.name):
            text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            # The same text often differs only in where its lines break.
            users = texts.setdefault(" ".join(text.split()), (text, []))[1]
            if name not in users:
                users.append(name)
for text, users in texts.values():
    lines += ["", "=" * 80, "For " + ", ".join(users), "", text]
result = "\n".join(lines) + "\n"

if "--check" in sys.argv:
    if OUT.read_text(encoding="utf-8") != result:
        sys.exit("Cargo.lock has changed: run packaging/third-party-licenses.py")
else:
    OUT.write_text(result, encoding="utf-8")
