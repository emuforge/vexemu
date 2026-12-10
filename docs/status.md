# Status

What works today, and what does not. [Roadmap](../ROADMAP.md) says what comes next. What games do
on vexemu belongs in its compatibility database on emuforge.org, and never here.

## The console

| Subsystem | State | Notes |
|---|---|---|
| MC68A09 CPU (`vex-m6809`) | working | Pages 1–3, all indexed modes, interrupts, `CWAI`/`SYNC`, exact bus/idle cycle accounting ([CPU](hw/cpu.md)) |
| MOS 6522 VIA & analog mux | working | Timers T1/T2, `PB7` ramp output, Shift Register Modes 4–6, CD4052B S&H, `PB5` joystick comparator ([VIA](hw/via.md)) |
| Analog vector display & P4 CRT | working | 480×640 portrait rasterizer, phosphor persistence, stationary dots, monochrome intensity plug point ([Vector](hw/vector.md)) |
| GI AY-3-8912 PSG & controllers | working | Reuses `forge-ym2149` (`Chip::Ay38910`) + external CD4052B audio DAC + 2 analog/4-button ports ([Sound](hw/sound.md)) |
| Built-in EXEC BIOS replacement | working | Clean-room implementation of ~85 public `$F000–$FFFF` routines, tuned via `forge-firmware` boundary watching; copyrighted *Mine Storm* omitted ([EXEC](hw/exec.md)) |
| Cartridges | working | Standard 4–32 KiB ROMs and 64 KiB `PB6`-bankswitched ROMs ([Cartridges](hw/cartridge.md)) |
| Savestates (`forge-state`) | working | Versioned sections (`VEXM`/`6809`/`VIA6`/`VECT`/`AUDI`), verified deterministic across reload |
| Accessories (Light Pen, 3D Imager) | planned | Not yet implemented; 3D Imager cartridges wait for color-wheel index signals |

## The app

- **`apps/vexemu`:** Standalone desktop/Android `forge-app` shell with analog joystick + D-pad,
  4-button + Start mapping, 3:4 portrait aspect ratio, menu overlay, and the optional
  `extras/overlays` and `extras/gpu-vectors` extras enabled by default (defaulting to `"None"` and
  `"Off"`).
- **`extras/overlays` (`vexemu-overlays`):** Loads player-supplied `.svg`, `.png`, and `.ovr`
  (540-wide ABGR4444) overlays from `<data_dir>/overlays/` and saves the chosen overlay per game.
- **`extras/gpu-vectors` (`vexemu-gpu-vectors`):** Optional Vulkan GPU vector renderer drawing
  anti-aliased `MAX`-blended beam segments directly from `vexemu-core`'s `VectorSegment` stream at
  exact window viewport resolution with native-resolution overlay compositing and zero-copy
  Vulkan-to-OpenGL sharing on Linux.
- **`apps/vexemu-libretro` & `apps/vexemu-wasm`:** Libretro and WebAssembly adapters over
  `vexemu::CORE` (with `overlays` enabled and `gpu-vectors` disabled).
- **`apps/vexemu-lab`:** Unattended `forge-sweep` compatibility lab (`games.tsv` populated with 37
  retail Vectrex releases).
- **`apps/vexemu-dev`:** Headless CLI (`run`, `verify`, `core`, `reload`) plus opt-in
  `--features firmware` boundary comparison (`compare`) via `forge-firmware`.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1, 2 | Single-binary `--core` and C API modes wait on forge's shared wrapping |
| 8 | Automatic speed-standard benchmark command is not yet wired (forge-wide) |
| 9 | Full retail library sweep and public compatibility database results are not published yet; interactive app test (`test-app`) not run yet |

## Known gaps and guesses

- **Cartridges calling `$E000–$EFFF` (*Mine Storm*) internals:** Because the copyrighted built-in
  *Mine Storm* game is omitted from our open-source EXEC replacement, *Fortress of Narzod* (which
  calls helper routines in `$E7D2–$EAF0`) does not run without those `$E000–$EFFF` routines yet.
- **EXEC music/explosion internals:** `Init_Music_chk` (`$F687`) and `Explosion_Snd` (`$F92E`) play
  clean-room audio using the documented `$C84F–$C867` RAM map, though envelope/twang state differs
  in detail from GCE's EXEC; `Random` (`$F517`) uses a clean-room 24-bit LFSR whose sequence differs
  from GCE's ([EXEC](hw/exec.md)).
- **3D Imager & Light Pen:** Not yet emulated; 3D Imager titles (*3D Crazy Coaster*, *3D Mine
  Storm*, *3D Narrow Escape*) wait on shutter-wheel index timing.
- **Analog non-idealities:** Integrator drift, phosphor burn-in, and DAC slew-rate nonlinearities
  are simplified to ideal integer integration ([Vector](hw/vector.md)).
