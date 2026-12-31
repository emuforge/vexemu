# vexemu

vexemu is a GCE Vectrex emulator core written from public hardware documentation, chip data
sheets, and tests in pure Rust. It includes its own open-source replacement for the Vectrex EXEC
BIOS (`$F000..$FFFF`), so your own cartridge file is the only file required.

These pages are built from the `docs/` folder of [the repository](https://github.com/emuforge/vexemu)
at `main`. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/vexemu/compatibility/), never in these pages.

## Ecosystem

vexemu runs standalone and across the broader [emuforge](https://emuforge.org) ecosystem:

- **[emuforge frontend](https://emuforge.org/frontend/):** one multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads verified `forge-c` cores on demand and shares savestates
  with standalone builds.
- **[emuserver](https://emuforge.org/server/):** self-hosted server for your own game library with
  in-browser play, Linux DMA-BUF zero-copy GPU vector streaming, cross-device savestate sync, and
  pairing with the emuforge app.
- **[wasmemu](https://emuforge.org/web/):** embeddable WebAssembly player and static packager
  serving vexemu's `stable` and `nightly` browser cores (with WebGPU/WebGL2 `VEC1` vector
  rendering) at `wasmemu.emuforge.org`.

## Using and building

- **[Using vexemu](using.md)**: running cartridges, analog/digital joystick and button controls,
  overlays, GPU vectors, vector tuning settings, and platform notes.
- **[Status](status.md)**: implemented hardware subsystems and apps, commandments status, and known
  gaps.
- **[Features](features.md)**: emuforge base features, GCE Vectrex hardware coverage, and optional
  extras.
- **[Development](development.md)**: building, `tools/check.sh`, `vexemu-dev`, `vexemu-lab`, and
  boundary-only `--features firmware` comparison.
- **[Releasing](releasing.md)**: CI workflows, published artifacts per platform, provenance
  attestations, and local release builds.
- **[Releases](releases.md)**: versioned release notes for stable tags.

## Design

- **[Architecture](architecture.md)**: crates, 1.5 MHz clocking, lazy VIA/vector/audio catch-up,
  and subsystem interactions.
- **[Performance](performance.md)**: core benchmarks, profiling, and bit-for-bit verified
  optimizations.
- **[Savestates](savestates.md)**: `forge-state` container format, versioned section table, and
  atomic validation rules.
- **[How it was made](how-it-was-made.md)**: owner decisions, agent work, public sources, and
  verification caveats.

## Hardware and formats

- **[The hardware](hw/README.md)**: system block diagram linking the MC68A09 CPU, MOS 6522 VIA and
  CD4052B analog multiplexer, analog vector CRT display, AY-3-8912 sound and analog controllers,
  cartridges and memory map, and the built-in EXEC BIOS replacement.

vexemu is licensed under the Mozilla Public License 2.0 (`COPYING`). Full credits and sources are
in [Attribution](../ATTRIBUTION.md). No game, EXEC ROM, or copyrighted overlay artwork is included.
