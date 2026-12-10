# GCE Vectrex games

vexemu plays games for the GCE Vectrex, a 1982 vector-display home console built around a Motorola
MC68A09 CPU, a MOS 6522 VIA driving an analog X/Y CRT beam, and a General Instrument AY-3-8912
sound chip. [Status](status.md) says what works today.

## Where it comes from

vexemu is our own implementation in Rust under **MPL-2.0**, written from public hardware
documentation, chip data sheets, and tests. It includes a built-in replacement for the Vectrex EXEC
BIOS so players only need their own game cartridges. See [Attribution](../ATTRIBUTION.md) and
[How it was made](how-it-was-made.md).

## What we added

- Cycle-stepped MC68A09 CPU, MOS 6522 VIA, analog vector deflection model, and phosphor CRT
  rasterizer in `vexemu-core`, reusing `forge-ym2149` for AY-3-8912 audio and controller buttons.
  Five bit-exact optimization passes cut CPU-mode frame time by 3.14× (and headless core time by
  1.94×) across an 8-game benchmark suite; see [Performance](performance.md).
- Clean-room built-in EXEC BIOS replacement (`$F000–$FFFF`) written from public interface
  documentation and observed cartridge behavior.
- Optional screen-overlay extra (`extras/overlays`, enabled by default in the app and defaulting
  to off) loading player-supplied `.svg`, `.png`, and `.ovr` overlays with per-game selection.
- Optional Vulkan GPU vector renderer extra (`extras/gpu-vectors`, enabled by default in the native
  app and defaulting to off) rendering `VectorSegment` beams at native window viewport resolution.
- Standalone app, libretro core, WebAssembly core, developer CLI (`vexemu-dev`), and unattended
  compatibility lab (`vexemu-lab`).
