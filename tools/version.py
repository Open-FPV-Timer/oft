#!/usr/bin/env python3
"""One version number for every part of OFT. The number is in the VERSION file; each part
keeps its own copy where its build reads it, and this script keeps the copies the same.

    tools/version.py            check that every copy matches VERSION (exit 1 if not)
    tools/version.py 0.3.0      set VERSION and every copy

A new Timer or Node adds its copy to PLACES. GPL-3.0-or-later.
"""
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent


def cargo(path):
    """The first `version = "..."` in a Cargo.toml: the package's (or the workspace's) own."""
    return (path, r'^(version = ")(\d+\.\d+\.\d+)(")', lambda v: v)


def rust_array(path, name):
    """`pub const NAME: [u8; 3] = [0, 2, 1];`"""
    return (path, rf"^(pub const {name}: \[u8; 3\] = \[)(\d+, \d+, \d+)(\])", lambda v: v.replace(".", ", "))


def c_define(path, name, part):
    return (path, rf"^(#define {name} )(\d+)()", lambda v: v.split(".")[part])


PLACES = [
    cargo("Cargo.toml"),                 # the workspace: the shared crates and oftd
    cargo("timers/rp2350/Cargo.toml"),
    cargo("nodes/stm32/Cargo.toml"),
    rust_array("nodes/stm32/src/board.rs", "FW_VERSION"),   # what the Node says in its hello
    c_define("nodes/c5/firmware/src/proto/oft.c", "OFT_FW_MAJOR", 0),
    c_define("nodes/c5/firmware/src/proto/oft.c", "OFT_FW_MINOR", 1),
    c_define("nodes/c5/firmware/src/proto/oft.c", "OFT_FW_PATCH", 2),
]


def main():
    new = sys.argv[1] if len(sys.argv) > 1 else None
    if new and not re.fullmatch(r"\d+\.\d+\.\d+", new):
        sys.exit(__doc__)
    if new:
        (REPO / "VERSION").write_text(new + "\n")
    want = (REPO / "VERSION").read_text().strip()
    wrong = 0
    for path, pattern, part in PLACES:
        f = REPO / path
        text = f.read_text()
        m = re.search(pattern, text, re.M)
        if not m:
            sys.exit(f"{path}: no line matching {pattern}")
        if m.group(2) == part(want):
            continue
        if new:
            f.write_text(text[: m.start(2)] + part(want) + text[m.end(2):])
            print(f"{path}: {m.group(2)} -> {part(want)}")
        else:
            print(f"{path}: has {m.group(2)}, VERSION says {want}")
            wrong += 1
    if wrong:
        sys.exit(1)
    print(f"version {want}" + ("" if new else ": every copy matches"))
    if new:
        print("now build each part once so the Cargo.lock files follow")


main()
