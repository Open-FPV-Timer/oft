# Getting OFT onto hardware: releases, the site, updates

Plan, agreed 2026-11-28; changed 2026-11-30 (one repo, see "One repo"). Not built, except
where it says so.

## The gap

Someone who is not the developer cannot get the firmware. As of 2026-11-28:

- **RP2350 Timer firmware:** no download anywhere. The built files are kept out of git and
  no repo has a release. The only route is to build from source.
- **Node firmware:** the flasher site (oft.reconfpv.com) installs the current build over
  USB. The file for updating a Node through its Timer is on the site at
  `firmware/esp32c5/firmware.bin`, but nothing says so.
- **`oftd` for a Raspberry Pi:** build from source.

## What a person should be able to do

Go to one site and get everything needed to install or update any Timer and any Node, with
the versions that belong together shown side by side.

## The three steps

1. **Releases.** One tag on this repo (`v0.2.1`) builds every part from that commit and
   publishes one GitHub release with the files a person needs. Releases are the storage:
   history, checksums, stable links.

   | Built from | Files | Used for |
   |---|---|---|
   | `timers/rp2350` | `oft-timer-rp2350.uf2` | first install over USB (hold BOOT, copy to the `RP2350` drive) |
   | | `oft-timer-rp2350.bin` | update from the Timer's page |
   | `nodes/c5` | `oft-node-c5.bin` | update through a Timer's page |
   | | `oft-node-c5-full.bin` | first install over USB with esptool, at offset 0 |
   | `timers/oftd` | `oftd` built for the Pi | install or update on a Raspberry Pi Timer |

   One version number across the set: a Timer, a Node and an `oftd` with the same number
   were built from the same commit and tested together. The number is in the `VERSION`
   file, and `tools/version.py` sets and checks every part's copy of it. Every file says
   which hardware it is for (`oft-timer-rp2350.uf2`, `oft-node-c5.bin`).

2. **The site, in this repo.** Until 2026-11-30 the flasher site was built from the
   `oft-node-c5` repo, which only knew about Nodes. The site for the whole system is a
   `site/` folder here, published by the release workflow, and offers:

   - Node firmware: flash from the browser (as now), and the file for updates.
   - RP2350 Timer firmware: the `.uf2` with the BOOT-button steps, and the `.bin`.
   - `oftd`: the program and how to install it.
   - Which versions belong together.

3. **Update from the Timer's page.** A Timer is often on a network with no internet, but
   the browser looking at its page usually has it. The page fetches the newest firmware
   from the site and hands it to the Timer, for the Timer itself and for its Nodes, so
   nobody downloads a file. It needs the site to serve the files to other pages
   (cross-origin), and the page to say plainly what it is about to install.

   This is a Timer's own management (spec, "What this document is"): it is not part of the
   OFT Protocol, and race software has no part in it.

## State

- **Steps 1 and 2 are built** (2026-12-01). `v0.2.1` is the first release, and
  oft.reconfpv.com is the site: the page, the Node's browser flasher under `node/`, and the
  release's files under `files/` (with `files/release.json` listing them, readable from
  other pages).
- The site builds no firmware. A change to the page is a push to `main`; the files it
  offers change only with a release.
- The files of `v0.2.1` were built by the release workflow and have not themselves run on
  hardware: the Timers ran the same source built on the developer's machine with the same
  compiler, and the Node file differs from a local build in 71 bytes (build time and hash).
- Step 3 (update from the Timer's page) is not built.

## One repo

Agreed 2026-11-30. The spec, the shared code, both Timers and both Node firmwares are in
the `oft` repo (`spec/`, `crates/`, `timers/`, `nodes/`), brought in with their history.
Before that they were five repos, the RP2350 firmware built against whatever commit of
`oft` sat beside it, and one fix was three branches. `nodes/c5` stays a fork of widscan58
with its files where upstream has them. `rh-oft` and `oft-hardware` stay separate.
