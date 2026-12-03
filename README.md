<picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Open-FPV-Timer/oft/main/brand/logo-dark.svg"><img src="https://raw.githubusercontent.com/Open-FPV-Timer/oft/main/brand/logo-light.svg" alt="OFT" height="56"></picture>

# OFT — Open FPV Timer

Everything that makes an OFT Timer: the spec, the code every Timer shares, the firmware for
each Timer and each Node, and the tools that test them. One version number covers the lot:
a Timer and a Node built from the same tag were tested together.

| Folder | What |
|---|---|
| [`spec/`](spec/) | The OFT spec (`oft-spec.md`), build notes and research. CC BY 4.0 |
| `crates/` | Rust code shared by every Timer and Node: `oft-nodelink`, `oft-core`, `oft-esprom`, `oft-sim` |
| `web/` | `timer.html`, the page every Timer serves |
| [`timers/oftd/`](timers/oftd/) | Timer for Linux (a Raspberry Pi, a PC); `--fake` runs with no hardware |
| [`timers/rp2350/`](timers/rp2350/) | Timer firmware for the Waveshare RP2350-POE-ETH (build B1) |
| [`nodes/c5/`](nodes/c5/) | Node firmware for the ESP32-C5: a fork of widscan58, kept as upstream lays it out |
| [`nodes/stm32/`](nodes/stm32/) | Node firmware for RotorHazard-style STM32 boards with RX5808 receivers |
| `bench/` | Tests that run against any Timer: conformance, load, the page's channel planner |
| `brand/` | The OFT mark: logo, tab icon, and the pictures for GitHub |
| `site/` | The OFT page, [oft.reconfpv.com](https://oft.reconfpv.com/): install and update steps, and the files of the latest release |

Kept in their own repos: [rh-oft](https://github.com/Open-FPV-Timer/rh-oft) (the RotorHazard
plugin, which RotorHazard installs from its own repo) and
[oft-hardware](https://github.com/Open-FPV-Timer/oft-hardware) (boards and cases).

## Adding a Timer or a Node

A new **Timer** goes in `timers/<board>/`. It uses `oft-core` and `oft-nodelink` for
detection, clock mapping and the Node link, serves `web/timer.html` at `/` and the OFT
Protocol (spec §6) under `/oft/v1`, and must pass `bench/conformance.py`. Firmware for a
bare-metal target is its own package (see `exclude` in `Cargo.toml`), with its own lock
file; a Timer that runs on an operating system joins the workspace as `oftd` does.

A new **Node** goes in `nodes/<chip>/`. It speaks the Node link (spec §5); Rust firmware
uses `oft-nodelink` for the frames, anything else follows the spec and
`nodes/c5/firmware/src/proto` as the worked example. A Node needs nothing from the Timers:
any Timer drives any Node.

Each folder has a README saying what the hardware is, how to build, and what the files it
builds are called.

The files a build produces say what they are for: `oft-timer-<board>` and
`oft-node-<chip>`. The version is one number for the whole repo, in `VERSION`;
`tools/version.py 0.3.0` sets it everywhere a build reads it, `tools/version.py` checks
that every copy matches, and a new Timer or Node adds its copy to the list in that script.

`nodes/c5/` is a fork of [widscan58](https://github.com/CapnBry/widscan58) and its files
are left where upstream has them, so upstream's fixes still apply:

```sh
git remote add widscan58 https://github.com/CapnBry/widscan58.git   # once
git fetch widscan58
git merge -X subtree=nodes/c5 widscan58/main
```

## Releases and the site

A release is a tag. It builds the RP2350 Timer, the C5 Node and `oftd` for the Pi from that
one commit and publishes them as one GitHub release (`.github/workflows/release.yml`):

```sh
tools/version.py 0.3.0          # then commit
git tag v0.3.0 && git push origin main v0.3.0
```

A tag with a suffix (`v0.3.0-rc1`) makes a pre-release with the same files, to try on
hardware first; the site ignores it.

The site builds no firmware: it shows the files of the latest release. A change to the
page (`site/`) or to the Node's browser flasher (`nodes/c5/web/`) is published by pushing
it to `main`, with no tag (`.github/workflows/site.yml`).

## The shared code

| Crate | `no_std` | What |
|---|---|---|
| `oft-nodelink` | ✅ | Node ↔ Timer link: COBS + CRC-16 frames, message types (spec §5) |
| `oft-core` | ✅ | `ClockMap` (Node clock → Timer clock), `Detector` (`edge_mid`, spec §8), `NodeHost` (one Node's Timer-side state), `sched` and `Hosts` (several Nodes: which Node watches which seat, spec §4.1) |
| `oft-sim` | std | Synthetic passes (`Scene`), a drifting `NodeClock`, and a `FakeNode` that speaks the link in memory |
| `oftd` | std | Linux Timer: serves the OFT Protocol (spec §6) over HTTP + WebSocket. `--fake` runs without hardware |

```sh
cargo test                                   # everything, no hardware needed
cargo test -p oft-sim --test detect print_margins -- --ignored --nocapture   # detection error table
cargo check -p oft-core -p oft-nodelink --target thumbv8m.main-none-eabihf   # RP2350 build check
```

Running a Timer with no hardware (`oftd --fake`), on a PC or on a Raspberry Pi:
[timers/oftd](timers/oftd).

## One protocol, two implementations

`oftd` and the RP2350 firmware ([timers/rp2350](timers/rp2350)) share `oft-core`
and `oft-nodelink` but build their HTTP replies in separate code. `bench/conformance.py`
keeps them in step: it asks a Timer the same questions and checks every reply against one
description of its shape. Run it against each kind after changing either:

```sh
bench/conformance.py --fake                          # builds and checks oftd --fake
bench/conformance.py http://192.168.1.50:7270        # any Timer; safe on one in use
```

## Control: one writer at a time

Any number of clients can watch a Timer; one at a time may change it (spec §6.6). A client
claims control on its stream, and while a claim holds control every write without the
holder's key is refused with 423. The logic is `oft_core::control`, shared by `oftd` and
the RP2350 firmware. The Timer's page shows who holds control (Setup, "Control"), is
read-only while another client does, and can hand control to any client that has claimed
it. With no claims, anyone may write: `curl -X PUT .../config` still works on a bench.

This is a technical control, not security. It keeps well-behaved clients from undoing each
other's settings. Everything is plain HTTP, so someone on the same network who means harm
can read the holder's key off the wire and write with it, or pose as the Timer's page. The
Timer is meant for the local race network only: keep it off networks strangers can join.

## Level units

A Node says what its level numbers measure (`oft_nodelink::msg::Level`): tenths of a dB for
a Node that computes signal power (the C5), millivolts for one that reads a receiver's
signal-strength pin (the STM32 + RX5808 Node). Samples, the noise floor, thresholds, `peak`
and `snr` are all in that unit, and `oft-core` does not care which. Both Timers publish it
as `nodes[].level` in `/info` (`{"unit":"dB","scale":0.1}` or `{"unit":"mV","scale":1}`), and
`web/timer.html` labels everything from it. Clients must read it and not assume dB
(spec §6.4).

## Channel plan and band survey (the Timer's page)

The **Channels** page of `web/timer.html` picks a channel for every pilot. Give it the
number of pilots on each video system (analog, HDZero, Walksnail race mode, DJI O4 race
mode) and whether to stay on Raceband; it searches each system's own channels for the set
with the widest spacing and the fewest third-order mixing products (2a − b) landing near
another pilot, and hands the result to Setup, where Apply puts it on the Timer.

**Survey the band** adds what is on the air: with every video transmitter off, the page sets
the Timer's seats to eight channels at a time, listens for 6 s on each batch (39 frequencies,
about 35 s), and puts the seats back. A channel whose steady level or bursts stand out
above the quiet part of the band is then avoided. The Timer does not time laps meanwhile.
It needs a Node that reports dB, and it hears what reaches the gate, not what reaches the
pilots' goggles. The survey and the pilot counts are kept in the browser.

All of it runs in the page over the existing protocol (`PUT /config`, the sample stream),
so both Timers have it and nothing was added to the spec. The planner is a block of the
page with no page state, checked by `node bench/planner_test.mjs`; its channel tables
(`SYSTEMS`) and weights (`PLAN`) are at the top of that block.

## Load tests

`bench/stress.mjs <timer>` loads a Timer with stream clients, page-like clients, short
connections, held connections and reports what a referee saw meanwhile: reads that failed
and how, drops and silences on every stream, samples and crossings left out, and the
Timer's own counts before and after. It only reads. `bench/slow_stream.py <timer>` is one
stream client that reads slowly or not at all, to check that crossings still arrive in
order and that a dead client is closed. The RP2350 Timer's numbers are in its README
("Load").

```sh
node bench/stress.mjs 192.168.1.50 --secs 60 --streams 2 --pages 1 --churn 3
python3 bench/slow_stream.py 192.168.1.50 --bytes-per-s 3000
```

The page itself is kept light on the Timer: it asks for the signal only while the chart
is on show, only for the seat on it, and not at all while another client holds control
(until "Show the signal anyway" is pressed).

## Design rules

- Timestamps are taken on the Node and mapped to the Timer clock; network latency never
  touches a lap time.
- `oft-core` has no I/O and no allocation. Hosts feed it decoded messages and their own
  SYNC/ping times.
- Everything above the radio is tested against `oft-sim` before it meets hardware. Real
  recordings replace synthetic scenes as they are captured.

## Acknowledgements

OFT started from reading other people's open work. These projects shaped it:

- **[FPVGateC5MK](https://github.com/LouisHitchcock/FPVGateC5MK)**,
  **[FPVGateC5RX](https://github.com/LouisHitchcock/FPVGateC5RX)** and
  **[FPVGate](https://github.com/LouisHitchcock/FPVGate)** by Louis Hitchcock. The main
  inspiration for this project. FPVGate showed that an ESP32-C5 can replace the
  hard-to-buy RX5808 as a lap-timing receiver, and FPVGateC5MK showed that one C5 can hop
  across a full heat of pilots fast enough to time them all. OFT's Node is built on that
  idea. FPVGate is licensed CC BY-NC-SA 4.0, so OFT takes the idea and its published
  measurements, not its code.
- **[widscan58](https://github.com/CapnBry/widscan58)** by CapnBry (GPL-3.0-or-later). The
  OFT Node firmware ([nodes/c5](nodes/c5)) is a fork
  of it: the scanner, tuning, level measurement and web flasher are widscan58's, and OFT
  adds a mode that streams levels to a Timer.
- **[esp-sdr](https://github.com/ESPARGOS/esp-sdr)** and
  **[C5VRX](https://github.com/Twotoz/C5VRX)**, which widscan58 builds on. They found and
  published the way to capture raw radio samples on the ESP32-C5 that all of the above
  depend on.
- **[RotorHazard](https://github.com/RotorHazard/RotorHazard)**. The enter/exit threshold
  model, the manual calibration mode and much of what we know about RX5808 timing come
  from reading its node firmware and server. OFT's RotorHazard plugin
  ([rh-oft](https://github.com/Open-FPV-Timer/rh-oft)) runs inside it.

The [research notes](spec/research-notes-2026-11.md)
record what we learned from each. If you like OFT, go and look at theirs.

GPL-3.0-or-later.
