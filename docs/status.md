# Status

What works today, and what does not. [Roadmap](../ROADMAP.md) says what comes next. What games do
on vexemu belongs in the
[compatibility database](https://emuforge.org/emulators/vexemu/compatibility/), never here.

## The console

| Subsystem | Crate | State |
|---|---|---|
| MC68A09 CPU | `crates/vex-m6809` | Working: Pages 1 to 3, all indexed modes, interrupts (`IRQ`/`FIRQ`/`NMI`), `CWAI`/`SYNC`, exact bus/idle cycle accounting ([CPU](hw/cpu.md)) |
| MOS 6522 VIA and analog mux | `crates/vexemu-core` (`via.rs`) | Working: Timers T1/T2, `PB7` ramp output, Shift Register Modes 4 to 6, CD4052B S&H, `PB5` joystick comparator ([VIA](hw/via.md)) |
| Analog vector display and P4 CRT | `crates/vexemu-core` (`vector.rs`) | Working: `480x640` portrait rasterizer, phosphor persistence, stationary dots, monochrome intensity plug point, `VectorSegment` stream ([Vector](hw/vector.md)) |
| GI AY-3-8912 PSG and controllers | `crates/vexemu-core` (`audio.rs`, `input.rs`) + `forge-ym2149` | Working: `Chip::Ay38910` + external CD4052B audio DAC resampled to 44,100 Hz stereo + 2 analog/4-button ports ([Sound](hw/sound.md)) |
| Built-in EXEC BIOS replacement | `crates/vexemu-core` (`exec.rs`) | Working: open-source implementation of public `$F000..$FFFF` routines, tuned via `forge-firmware` boundary watching; copyrighted *Mine Storm* omitted ([EXEC](hw/exec.md)) |
| Cartridges | `crates/vexemu-core` (`cartridge.rs`) | Working: standard 4 to 32 KiB ROMs and 64 KiB `PB6`-bankswitched ROMs ([Cartridges](hw/cartridge.md)) |
| Savestates (`forge-state`) | `crates/vexemu-core` | Working: versioned sections (`VEXM`/`6809`/`VIA6`/`VECT`/`AUDI`, all v1) with atomic clone-and-swap loading ([Savestates](savestates.md)) |
| Accessories (Light Pen, 3D Imager) | none | Planned: not yet implemented; 3D Imager cartridges wait for color-wheel index signals |

## The app

- **Standalone (`apps/vexemu`):** Desktop and mobile app over `forge-app` for Linux (x86-64 and
  arm64, glibc and musl), macOS (universal), iOS (arm64), Windows (x86-64), and Android (arm64);
  analog/digital joystick + D-pad, 4-button + Start mapping, 3:4 portrait aspect ratio, menu
  overlay, `Joystick mode` setting, default-built extras (`overlays`, `gpu-vectors`,
  `vector_tuning`), ten savestate slots, rewind, fast-forward, `--control`, and `--core`.
- **`extras/overlays` (`vexemu-overlays`):** Loads player-supplied `.svg`, `.png`, and `.ovr`
  (540-wide ABGR4444) overlays from `<data_dir>/overlays/` with per-game selection and opacity.
- **`extras/gpu-vectors` (`vexemu-gpu-vectors`):** Optional Vulkan GPU vector renderer drawing
  anti-aliased `MAX`-blended beam segments directly from `vexemu-core`'s `VectorSegment` stream at
  exact window viewport resolution with native-resolution overlay compositing, zero-copy
  presentation on Linux (Vulkan-to-OpenGL sharing), Android (`AHardwareBuffer`), and macOS
  (`IOSurface` via MoltenVK), and Linux dmabufs for streaming.
- **`vector_tuning` (`forge-extra-phosphor` + scaled rasterizer):** Phosphor persistence, line
  brightness (`1` to `9`), bloom glow (`Off`/`Low`/`Medium`/`High`), and `1x` to `3x` software
  render scale across standalone, libretro, and WebAssembly.
- **Libretro and `forge-c` (`apps/vexemu-libretro`):** Dual-export `cdylib` exposing both
  `retro_*` (`forge-libretro`) and `emuforge_*` (`forge-c`) over `vexemu::CORE` (with `overlays`,
  `vector_tuning`, and `gpu-vectors` enabled), embedded Vectrex controller SVG/layout, icon, and
  cartridge SHA-1/title identification.
- **WebAssembly (`apps/vexemu-wasm`):** Zero-import `wasm32-unknown-unknown` core via
  `forge-wasm` over `vexemu::CORE` (`vector_tuning` enabled, emitting `"VEC1"` GPU command packets
  for WebGPU/WebGL2 rendering and browser-native overlays).
- **Compatibility lab (`apps/vexemu-lab`):** Unattended `forge-sweep` runner with retail catalog
  (`games.tsv`, pure monochrome core with no extras).
- **Developer CLI (`apps/vexemu-dev`):** Headless `run`, `verify`, `core`, `reload`, plus opt-in
  `--features firmware` boundary comparison (`compare`) via `forge-firmware`.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 8 | Automatic speed-standard benchmark threshold is not yet wired in CI (baseline measurements are in [Performance](performance.md)). |
| 9 | Interactive desktop UI check (`test-app`) has not been run across all release platforms yet. |

## Known gaps and guesses

- **Cartridges calling `$E000..$EFFF` (*Mine Storm*) internals:** Because the copyrighted built-in
  *Mine Storm* game is omitted from our open-source EXEC replacement, cartridges that call
  internal helper addresses in `$E000..$EFFF` are not yet supported.
- **EXEC music/explosion internals:** `Init_Music_chk` (`$F687`) and `Explosion_Snd` (`$F92E`) play
  clean-room audio using the documented `$C84F..$C867` RAM map, though envelope/twang state differs
  in detail from GCE's EXEC; `Random` (`$F517`) uses a clean-room 24-bit LFSR whose sequence differs
  from GCE's ([EXEC](hw/exec.md)).
- **3D Imager and Light Pen:** Not yet emulated; 3D Imager titles wait on shutter-wheel index
  timing.
- **Analog non-idealities:** Integrator drift, phosphor burn-in, and DAC slew-rate nonlinearities
  are simplified to ideal integer integration ([Vector](hw/vector.md)).
