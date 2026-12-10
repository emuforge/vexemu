# Features

vexemu has the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
that every emuforge core has, and emulates the GCE Vectrex's hardware. **State** is
*done*, *planned*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| One binary with standard wrapping: standalone, `--core`, C API and libretro | planned (standalone, libretro, and Wasm done; single-binary `--core`/C API wait on forge) |
| A game from its file on the command line, and the base's options | done |
| The menu overlay, from forge: pause, savestates, controls, settings, reset and quit | done |
| Window and fullscreen, aspect ratio, VSync, frame rate on screen, screenshots | done |
| Sound and volume | done |
| Gamepads on every port, plugged in at any time, and the keyboard | done |
| Standard button mapping, with every control able to be mapped again | done |
| The console's own saves | not for this console (retail Vectrex cartridges have no battery RAM) |
| Ten savestate slots for each game, with pictures, and starting from a state | done |
| Settings kept between runs, and changed while a game runs | done |
| Rewind and fast forward, from forge (stepped core) | planned (waiting on forge-app) |
| 3D picture options (render scale, FXAA, anisotropic filtering) | not for this console (2D analog vector CRT) |
| Widescreen setting | not for this console (fixed 3:4 portrait CRT) |
| Rumble | not for this console |
| Disc or disk drive speed | not for this console (cartridges only) |
| CPU execution mode choice | not for this console (1.5 MHz 6809 interpreter) |
| Host performance profile | not for this console (low CPU cost) |

## The console's hardware

| Hardware | State |
|---|---|
| Cartridge files (`.vec`, `.bin`, `.rom`, headerless; `.zip` via `forge-app`) | done |
| Timing standard (1.5 MHz E-clock, 50 Hz nominal refresh; hardware-identical worldwide) | done |
| Standard cartridges up to 32 KiB (`$0000–$7FFF`) | done |
| 64 KiB bankswitched cartridges via VIA `PB6` | done |
| Two 4-button analog-joystick controllers (Ports 1 and 2) | done |
| Built-in EXEC BIOS replacement (`$F000–$FFFF`, omitting copyrighted *Mine Storm*) | done |
| Light Pen accessory | planned |
| 3D Imager color shutter wheel accessory | planned |

## Extras

Everything else is an
[extra](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras):
an optional crate that plugs in.

- **`extras/overlays` (`vexemu-overlays`):** Pluggable translucent CRT screen-overlay extra
  (enabled by default in `apps/vexemu`, `vexemu-libretro`, and `vexemu-wasm` behind the `overlays`
  Cargo feature; defaults to `None` so core output and lab sweeps stay pure monochrome P4 vector).
  Loads player-supplied `.svg`, `.png`, and `.ovr` (540-wide ABGR4444) overlays from the app's
  `overlays/` data folder and remembers each game's chosen overlay per game (`per_game: true` in
  `forge-app`).
- **`extras/gpu-vectors` (`vexemu-gpu-vectors`):** Pluggable Vulkan GPU vector renderer extra
  (enabled by default in native `apps/vexemu` behind the `gpu-vectors` Cargo feature; excluded from
  `vexemu-wasm`, `vexemu-libretro`, and `--no-default-features` builds; defaults to `Off`). Draws
  crisp 1-pixel anti-aliased `MAX`-blended vector segments directly from `vexemu-core`'s LLE
  `VectorSegment` stream at the exact arbitrary/fractional window viewport resolution
  (`Screen::viewport()`), with native-resolution `.svg`/`.png`/`.ovr` overlay compositing and
  zero-copy Vulkan-to-OpenGL sharing on Linux.
