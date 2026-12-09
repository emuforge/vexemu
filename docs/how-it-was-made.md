# How vexemu was made

vexemu is **our own implementation, written from public hardware documentation, chip data sheets,
tests, and black-box observations**, licensed under **MPL-2.0**. It is not called a clean room:
AI agents wrote it alongside a person, and what they learned in training cannot be ruled out. No
other Vectrex or 6809 emulator's source code was ported or read, and no disassembly or bytes of
GCE's EXEC ROM or built-in *Mine Storm* were used.

## Key decisions

1. **From scratch under MPL-2.0:** The GCE Vectrex hardware (MC68A09, MOS 6522 VIA, GI AY-3-8912,
   and bipolar DAC/integrator CRT) is thoroughly documented in public chip manuals and GCE's
   programmer documentation, making a clean-room Rust implementation straightforward and cleanly
   licensable under MPL-2.0.
2. **Reusing `forge-ym2149`:** emuforge's shared `forge-ym2149` crate already implemented the
   General Instrument AY-3-8910 / AY-3-8912 (`Chip::Ay38910`) with 8-clock half-steps, 16-step
   envelope, 4-bit logarithmic DAC, and direction-gated I/O Port A, so `vexemu-core` reuses it
   directly.
3. **Standalone `vex-m6809` CPU crate:** The Motorola MC68A09 core lives in its own crate with a
   minimal `Bus` trait (`read`, `fetch`, `write`, `idle`) so every bus cycle is accounted for
   accurately and the CPU can be tested and reused independently.
4. **Built-in EXEC BIOS replacement (`$E000–$FFFF`):** Written in Rust in
   `crates/vexemu-core/src/exec.rs` from public Vectrex Programmer's Manual interface specs,
   clean-room mathematical tables (sine/cosine and 12-TET AY-3-8912 periods), an original 5×7
   uppercase raster font, and black-box boundary watching against a developer's own EXEC dump via
   `vexemu-dev --features firmware` (`forge-firmware`). Copyrighted *Mine Storm* is omitted.
5. **Pluggable overlays extra (`extras/overlays`):** Translucent colored screen overlays are
   central to how players experience the Vectrex, so `extras/overlays` (`vexemu-overlays`) is a
   workspace member baked into `apps/vexemu`, `apps/vexemu-libretro`, and `apps/vexemu-wasm`
   behind the on-by-default `overlays` Cargo feature, while defaulting to `"None"` (pure monochrome
   P4 vector) so `vexemu-core` and `vexemu-lab` stay pure and unencumbered. It provides built-in
   original color-filter overlays and loads player-supplied `.ovr` (540-wide ABGR4444) and `.png`
   files from `<data_dir>/overlays/`.

## Milestones

1. Scaffold, MPL-2.0 license, `ATTRIBUTION.md`, documentation skeleton, and Logo B (curved blue
   CRT in matte bezel with phosphor `vex` / `vx`).
2. `crates/vex-m6809` full MC6809 CPU (Pages 1–3, indexed postbytes, interrupts, `forge-state`,
   cycle-accounting unit tests) and `docs/hw/cpu.md`.
3. `crates/vexemu-core` hardware subsystems (MOS 6522 VIA + CD4052B mux, analog CRT integrators
   and P4 phosphor rasterizer, AY-3-8912 + external audio DAC, standard/PB6 cartridges, lazy-catchup
   bus) and `docs/hw/{via,vector,sound,cartridge}.md`.
4. Built-in EXEC replacement (`crates/vexemu-core/src/exec.rs`), `docs/hw/exec.md`, and
   `apps/vexemu-dev` with `forge-firmware` boundary comparison.
5. Standalone app (`apps/vexemu`), overlay extra (`extras/overlays`), libretro, WebAssembly,
   compatibility lab (`apps/vexemu-lab`), and CI release workflow.
6. First retail library testing and 12-game `forge-firmware` boundary comparison pass fixing
   `Read_Btns_Mask`, `Clear_x_b_a`, BCD `Add_Score_*`, `Rise_Run_*`, `Rot_VL_*`, `Xform_*`,
   `Dec_Counters`, register post-conditions, `.ovr` overlay format support, and populating
   `apps/vexemu-lab/games.tsv`.
