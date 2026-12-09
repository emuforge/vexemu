# Roadmap

What vexemu will build, in order. [Status](docs/status.md) says where it is now.

1. **Scaffold, license, and logo:** MPL-2.0 repository layout, `ATTRIBUTION.md`, documentation
   structure, and logo (`vexemu-text.svg`, `vexemu-icon.svg`, `vexemu-mark.svg`, Linux icon).
2. **MC6809 CPU (`vexemu-core::cpu`):** Full MC68A09 instruction set (Pages 1, 2, and 3), all
   indexed addressing modes, exact cycle timings, interrupts (`NMI`, `FIRQ`, `IRQ`, `SWI`/`SWI2`/`SWI3`,
   `CWAI`, `SYNC`), savestate support, and unit tests.
3. **Hardware subsystems:**
   - Memory bus (`$0000–$7FFF` cartridge + PB6 64 KB bankswitching, `$C800–$CFFF` 1 KB RAM,
     `$D000–$D7FF` VIA, `$E000–$FFFF` EXEC ROM).
   - MOS 6522 VIA (`T1`, `T2`, Shift Register modes, `PCR`/`ACR`, `CA1`/`CA2`/`CB1`/`CB2`, `IFR`/`IER`).
   - Analog vector generator & CRT phosphor renderer (CD4052B mux, X/Y integrators, zero/ramp/blanking,
     Z brightness, phosphor persistence, deterministic portrait rasterizer).
   - GI AY-3-8912 PSG and 2-port analog/4-button controller interface via `forge-ym2149`.
4. **Built-in EXEC BIOS replacement (`$F000–$FFFF`):** Clean-room MC6809/Rust implementation of the
   public Vectrex Executive routines (boot, vector drawing, raster text/font, math/trig, joystick
   polling, music/sound playback, explosion, scoring, object collision) plus `vexemu-dev` with
   `forge-firmware` boundary comparison.
5. **Front ends, overlay extra, lab, and packaging:**
   - `apps/vexemu` (standalone `forge-app`), `extras/overlays` (`vexemu-overlays` baked in by
     default behind the `overlays` feature), `apps/vexemu-libretro`, `apps/vexemu-wasm`, and
     `apps/vexemu-lab` (`forge-sweep`).
   - Linux/macOS/Android/Wasm CI release configuration.
6. **Library validation and tuning:** Run retail Vectrex cartridges through `vexemu-dev` and
   `vexemu-lab`, fix EXEC and VIA timing edge cases, document findings, and optimize core speed.
7. **Post-launch accessories:** Light Pen, 3D Imager color shutter wheel, and extended homebrew
   cartridge mappers.
