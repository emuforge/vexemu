# GCE Vectrex games, with built-in EXEC BIOS

vexemu plays games for the GCE Vectrex, the 1982 vector-display home console built around a
Motorola MC68A09 CPU, a MOS 6522 VIA driving an analog X/Y CRT beam, and a General Instrument
AY-3-8912 sound chip, straight from `.vec`, `.bin`, `.rom`, or `.zip` cartridge images. **There is
no proprietary EXEC BIOS ROM to supply:** vexemu includes its own built-in replacement for the
Vectrex EXEC (`$F000..$FFFF`), so **your own game is the only file it needs**.

Builds are published for Linux (x86-64 and arm64, glibc and musl), macOS (universal), iOS (arm64),
Windows (x86-64), Android (arm64), libretro / `forge-c`, and WebAssembly. [Status](status.md) says
what is implemented and where the known gaps are.

## Where it comes from

vexemu is our own implementation in pure Rust under MPL-2.0, written from public Motorola MC6809,
MOS 6522 VIA, GI AY-3-8912, and GCE Vectrex hardware documentation and tests rather than ported
from another emulator. [Attribution](../ATTRIBUTION.md) and [How it was made](how-it-was-made.md)
record every source used.

## What we added

- **Built-in EXEC BIOS replacement:** Open-source implementation of the public `$F000..$FFFF` EXEC
  entry points, 5x7 raster font, trig/note tables, and system RAM conventions, refined via
  boundary-only `forge-firmware` observations ([Built-in EXEC BIOS](hw/exec.md)).
- **Cycle-timed analog vector core:** MC68A09 CPU (`vex-m6809`), MOS 6522 VIA + CD4052B analog
  multiplexer, continuous 1.5 MHz X/Y deflection integrators, P4 white-phosphor `480x640` portrait
  rasterizer, and `forge-ym2149` AY-3-8912 + external audio DAC. Five bit-exact optimization passes
  cut CPU-mode frame time by 3.14x and headless core time by 1.94x ([Performance](performance.md)).
- **Pluggable overlays, Vulkan GPU vectors, and CRT vector tuning:** Default-built optional extras
  (`extras/overlays` for player-supplied `.svg`, `.png`, and `.ovr` color filters;
  `extras/gpu-vectors` for native-viewport Vulkan beam rendering on desktop; and `vector_tuning`
  for phosphor persistence, line brightness, bloom glow, and 1x to 3x software render scaling),
  defaulting to stock pure monochrome P4 output ([Using vexemu](using.md)).
- **Standard emuforge modes:** Standalone app, dual-export libretro / `forge-c` core, zero-import
  WebAssembly core, compatibility lab (`vexemu-lab`), and headless developer CLI (`vexemu-dev`).
