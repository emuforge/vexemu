# Attribution

**vexemu is our own implementation, written from public documentation and tests**, under MPL-2.0
(`COPYING`). It is not called a clean room: AI agents wrote it with a person, and what they learned
in their training cannot be ruled out. It is not ported from any other Vectrex emulator's source
code. The way it is made is in
[the harness](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md), and
[How it was made](docs/how-it-was-made.md) records the decisions and steps.

It rests on the research of many people. They have no part in vexemu: please report its problems
here, and not to them.

## Sources used (facts only)

- **Motorola Semiconductor Products Inc.**, *MC6809 / MC6809E 8-Bit Microprocessing Unit Data
  Sheet* and *MC6809–MC6809E Microprocessor Programming Manual* (M6809PM): 6809 register set,
  instruction encodings (Page 1, Page 2 `$10`, Page 3 `$11`), indexed addressing postbytes,
  condition codes, `DAA`, `MUL`, `SEX`, `EXG`/`TFR`, `CWAI`/`SYNC`, `SWI`/`SWI2`/`SWI3`,
  `IRQ`/`FIRQ`/`NMI`, and cycle counts.
- **MOS Technology / Synertek / Rockwell**, *SY6522 / R6522 Versatile Interface Adapter (VIA) Data
  Sheet*: 16-register interface (`ORB/IRB`, `ORA/IRA`, `DDRB`, `DDRA`, `T1`, `T2`, `SR`, `ACR`,
  `PCR`, `IFR`, `IER`), Timer 1/2 free-run and one-shot modes, Shift Register modes (including Mode
  4/6 shift-out for vector blanking patterns), `CA1`/`CA2`/`CB1`/`CB2` control lines, and interrupt
  flag behavior.
- **General Instrument Corporation**, *AY-3-8910 / AY-3-8912 Programmable Sound Generator Data
  Manual*: 3 tone channels, 17-bit LFSR noise generator, 16-step envelope generator, 4-bit
  logarithmic DAC, and 8-bit I/O port A (implemented in `forge-ym2149` as `Chip::Ay38910`).
- **Public GCE Vectrex hardware and programming documentation** (facts only): memory map (32 KB
  cartridge ROM `$0000–$7FFF`, 1 KB RAM `$C800–$CFFF`, VIA `$D000–$D7FF`, EXEC ROM `$E000–$FFFF`),
  PB6 64 KB cartridge bankswitching, CD4052B analog multiplexer wiring (`SEL0`/`SEL1`, Y sample-and-hold,
  X/Y zero/ramp integrators, Z-axis brightness DAC, audio DAC), analog joystick comparator (`PB5`),
  AY-3-8912 `BC1`/`BDIR` wiring on VIA `PB3`/`PB4`, and public EXEC ROM entry point specifications
  (`$F000–$FFFF`) and system RAM variables (`$C800–$C87F`).
- **EXEC ROM replacement:** Written from scratch in Rust/MC6809 source from public Vectrex
  programmer documentation and observed cartridge calls/reads at the boundary. Never disassembled;
  none of GCE's EXEC ROM or built-in *Mine Storm* bytes are in this repository. Only known-good
  SHA-1 hashes are kept as facts for `vexemu-dev --features firmware`.

## What was not used

- The source code of VecX, ParaJVE, Vide, MAME (`vectrex`, `m6809`, `via6522`), MESS, BizHawk,
  Mednafen, or any other Vectrex or 6809 emulator, in any language or form (including HDL/FPGA
  cores).
- Disassemblies, commented listings, or raw bytes of GCE's Vectrex EXEC ROM or built-in
  *Mine Storm* ROM.
- Copyrighted GCE/Milton Bradley screen overlay artwork (our optional `extras/overlays` crate
  loads only player-supplied `.svg`, `.png`, and `.ovr` files from the app's `overlays/` folder).

## Tools and shared crates

| What | By | License | Used for |
|---|---|---|---|
| [forge](https://github.com/emuforge/forge) | emuforge contributors | MPL-2.0 | App shell, menu, savestates, PSG (`forge-ym2149`), firmware watcher (`forge-firmware`), lab (`forge-sweep`), libretro, and WebAssembly adapters |

- **The `pulseaudio` crate** by Colin Marc (MIT) is used via `forge` for Linux sound.
- **The gamepad mappings** in `gilrs` come from the SDL game controller database.
- This software is based in part on the work of the Independent JPEG Group (through the
  `jpeg-encoder` crate, which writes screenshots).
