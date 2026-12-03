#!/usr/bin/env python3
"""Put the OFT site together from the files of a release. No firmware is built here.

    site/build.py flasher RELEASE OUT      stage the Node firmware for the browser flasher
                                           (OUT is nodes/c5/web/public/firmware, before its build)
    site/build.py site RELEASE NODE_UI OUT the whole site: the page, files/ and node/

RELEASE is a folder holding a release's files, as `gh release download` leaves it.
GPL-3.0-or-later.
"""
import hashlib
import html
import json
import shutil
import sys
from pathlib import Path

SITE = Path(__file__).resolve().parent
# The files the page offers. A release without one of them is not published as a site.
FILES = ["oft-timer-rp2350.uf2", "oft-timer-rp2350.bin", "oft-node-c5.bin", "oft-node-c5-full.bin",
         "oftd-linux-arm64.tar.gz"]


def sha256(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def release(folder: Path) -> dict:
    info = json.loads((folder / "release.json").read_text())
    missing = [f for f in FILES if not (folder / f).is_file()]
    if missing:
        sys.exit(f"release {info['tag']} has no {', '.join(missing)}")
    return info


def flasher(rel: Path, out: Path) -> None:
    """The flasher (nodes/c5/web/src/serial/flasher.ts) writes what manifest.json lists: here
    the one file that holds bootloader, partition table and firmware, at offset 0."""
    info = release(rel)
    src = rel / "oft-node-c5-full.bin"
    (out / "esp32c5").mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, out / "esp32c5" / "oft-node-c5-full.bin")
    manifest = {"name": "OFT Node", "version": info["tag"], "date": info["date"],
                "builds": [{"chipFamily": "ESP32-C5", "parts": [
                    {"path": "esp32c5/oft-node-c5-full.bin", "offset": 0,
                     "size": src.stat().st_size, "sha256": sha256(src)}]}]}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print("flasher:", manifest["version"], src.stat().st_size, "bytes")


def size(n: int) -> str:
    return f"{n / 1024:.0f} KB" if n < 1024 * 1024 else f"{n / 1024 / 1024:.1f} MB"


def site(rel: Path, node_ui: Path, out: Path) -> None:
    info = release(rel)
    if out.exists():
        shutil.rmtree(out)
    (out / "files").mkdir(parents=True)
    rows, listed = [], []
    for name in FILES:
        src = rel / name
        shutil.copyfile(src, out / "files" / name)
        digest = sha256(src)
        listed.append({"name": name, "size": src.stat().st_size, "sha256": digest})
        rows.append(f'<tr><td><a href="files/{name}" download>{name}</a></td>'
                    f"<td>{size(src.stat().st_size)}</td><td><code>{digest}</code></td></tr>")
    # For anything that wants the newest files without reading the page (a Timer's own page).
    (out / "files" / "release.json").write_text(json.dumps({**info, "files": listed}, indent=2) + "\n")
    shutil.copytree(node_ui, out / "node")
    for name in ("logo.svg", "favicon.svg"):
        shutil.copyfile(SITE.parent / "brand" / name, out / name)
    for f in SITE.iterdir():
        if f.name not in ("build.py", "index.html") and f.is_file():
            shutil.copyfile(f, out / f.name)
    page = (SITE / "index.html").read_text()
    for key, value in {"version": info["version"], "tag": info["tag"], "date": info["date"][:10],
                       "commit": info["commit"][:7], "rows": "\n".join(rows)}.items():
        page = page.replace("{{" + key + "}}", value if key == "rows" else html.escape(value))
    if "{{" in page:
        sys.exit("index.html has a placeholder this script does not fill")
    (out / "index.html").write_text(page)
    print("site:", info["tag"], "->", out)


def main() -> None:
    a = sys.argv[1:]
    if len(a) == 3 and a[0] == "flasher":
        flasher(Path(a[1]), Path(a[2]))
    elif len(a) == 4 and a[0] == "site":
        site(Path(a[1]), Path(a[2]), Path(a[3]))
    else:
        sys.exit(__doc__)


main()
