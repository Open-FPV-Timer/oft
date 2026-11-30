# oftd — OFT Timer for Linux

A Timer that runs on a Raspberry Pi or a PC, with its Node on a serial port. It serves the
OFT Protocol (spec §6) on port 7270 and the same page as every other Timer
(`web/timer.html`), on the shared `oft-core` detection and clock mapping. `--fake` runs it
with a simulated Node, for testing race software with no hardware.

Run these from the top of the repo:

```sh
cargo build -p oftd
target/debug/oftd --fake                     # simulated Node, serves on 0.0.0.0:7270
target/debug/oftd --serial /dev/ttyACM0      # real Node
```

`--fake` is the mock Timer for testing race software without hardware. It starts with one
seat; set up to 8 with `PUT /oft/v1/config` (or on its page, `http://localhost:7270/`) and
every seat gets its own simulated pilot. Seat 0 laps every `--fake-lap-s` seconds (default
8), each further seat `--fake-lap-spread` percent slower (default 4), and each lap varies
by up to `--fake-lap-jitter-s` (default 0.3). The laps are the same on every run. As with
a real Node, the seats share its sample rate: 1000 samples/s with one seat, 125 with eight.

With a real Node, `oftd` keeps its saved settings in `~/.config/oftd/settings.json`
(`--settings <file>` to choose, `--no-settings` for none; `--fake` keeps none unless given a
file). "Save as power-on settings" on the page writes the config in use there, and the
next start comes back with it.

Its id is `oft-` and four hex digits that stay the same on one machine (from
`/etc/machine-id`).

`oftd` advertises itself over mDNS as `<id>._oft._tcp.local.` (spec §6.1); `--no-mdns` turns
that off, `--id` sets the id. `cargo test -p oftd --test api mdns -- --ignored` checks the
advertisement on a host with multicast.

## What is protocol and what is not

`oftd` serves the OFT Protocol (spec §6) for race software. Its own page, and the things
that page does on this Timer (updating the Node's firmware, `/fw/node`), are not part of
the protocol: `/info` points to the page with `manage_url` and lists what it can do here
under `manage`. `/status` carries `problems` (`node_missing` when the Node is not
answering).

## On a Raspberry Pi timer

`cross/build-pi.sh` (run from anywhere) builds `oftd` for a 64-bit Raspberry Pi in Docker. Copy the binary and
`dist/install-service.sh` to the Pi and run `sudo ./install-service.sh` there: it installs
`oftd` as a service on the Pi's UART (`/dev/ttyAMA0`), started at every boot. Run it again
to update.

On a RotorHazard-style board whose Node is an STM32 (a NuclearHazard, for one), tell `oftd`
which GPIOs hold the STM32's reset and BOOT0 lines and the Timer page can update the Node's
firmware (`/fw/node`), as the RP2350 Timer does for a C5:

```sh
sudo ./install-service.sh /dev/ttyAMA0 --stm32-reset-gpio 17 --stm32-boot0-gpio 27
```

For an ESP32-C5 Node wired to the Pi's UART (the C5's D6/D7) with its EN and BOOT pins on
two GPIOs, the same works with `--esp-en-gpio <n> --esp-boot-gpio <n>`. The protocol is the
`oft-esprom` crate, which the RP2350 Timer uses too. A C5 on the Pi's USB is not updated by
`oftd` yet: flash it over its own USB port.

The first time it replaces firmware that is not an OFT Node's, it saves what was on the chip
as `~/.config/oftd/node-backup-<hash>.bin`.
