# Architecture

How vexemu is put together, which clocks drive it, and how its processors and chips communicate.

## The parts

| Crate | Role |
|---|---|
| `crates/vex-m6809` | Standalone Motorola MC68A09 CPU core (`#![forbid(unsafe_code)]`, `forge-state` `Stateful`), communicating solely through the `Bus` trait (`read`, `fetch`, `write`, `idle`) |
| `crates/vexemu-core` | Pure, deterministic stepped Vectrex console: memory bus, cartridge loader (`cartridge.rs`), MOS 6522 VIA + CD4052B analog mux (`via.rs`), analog CRT integrators and P4 phosphor rasterizer (`vector.rs`), GI AY-3-8912 PSG via `forge-ym2149` + external audio DAC (`audio.rs`), controller inputs (`input.rs`), and clean-room EXEC BIOS replacement (`exec.rs`) |
| `extras/overlays` (`vexemu-overlays`) | Optional pluggable CRT overlay extra: loads player-supplied `.svg`, `.png`, and `.ovr` (540-wide ABGR4444) overlays from `overlays/` with per-game selection |
| `extras/gpu-vectors` (`vexemu-gpu-vectors`) | Optional pluggable Vulkan GPU vector renderer extra: draws anti-aliased `MAX`-blended `VectorSegment` beams at exact window viewport resolution with native-resolution overlay compositing and zero-copy Vulkan-to-OpenGL sharing |
| `apps/vexemu` | Standalone `forge-app` shell (`default = ["activity", "overlays", "gpu-vectors"]`), desktop/Android entry points, button mapping, and `CORE` / `EMULATOR` definitions |
| `apps/vexemu-libretro` | One-line `forge-libretro` adapter exporting `vexemu::CORE` (`overlays` enabled, `gpu-vectors` disabled) |
| `apps/vexemu-wasm` | One-line `forge-wasm` adapter exporting `vexemu::CORE` (`overlays` enabled, `gpu-vectors` disabled) |
| `apps/vexemu-lab` | Headless `forge-sweep` compatibility lab (`vexemu-core` only, no extras active) |
| `apps/vexemu-dev` | Headless developer CLI (`run`, `verify`, `core`, `reload`, and opt-in `--features firmware` `compare` via `forge-firmware`) |

## Time and clocks

The GCE Vectrex derives every digital clock from a single **6 MHz crystal** divided by 4:

- **MC68A09 E-clock:** **1.5 MHz** (`1,500,000 Hz`, 30,000 E-cycles per nominal 50 Hz frame).
- **MOS 6522 VIA (`T1`, `T2`, `SR`):** clocked at **1.5 MHz** (1 E-cycle per timer tick; Shift
  Register Mode 6 shifts 1 bit every 2 E-cycles).
- **GI AY-3-8912 PSG:** clocked at **1.5 MHz** (`forge-ym2149` `Chip::Ay38910`, 8 clocks per
  half-step, resampled with an exact integer phase accumulator to **44,100 Hz** stereo = 882
  stereo frames per 50 Hz video frame).
- **Analog CRT integrators:** integrated continuously at **1.5 MHz** E-clock resolution whenever
  `~ZERO` is inactive and `~RAMP` is active.

## How the chips talk

- **CPU ↔ Cartridge / RAM / EXEC:** `SystemBus` increments `console.cycle` by 1 per bus read,
  fetch, or write, and by `n` on `Bus::idle(n)`. Accesses to `$0000–$7FFF` (cartridge),
  `$C800–$CFFF` (1 KiB RAM), and `$E000–$FFFF` (EXEC ROM) complete directly with zero peripheral
  overhead.
- **CPU ↔ VIA (`$D000–$D7FF`):** Any read or write to VIA space synchronizes VIA timers, Shift
  Register, analog integrators, and PSG audio up to the exact current E-cycle first, then applies
  the register access and recomputes `next_irq_cycle`.
- **VIA ↔ Analog Vector Display:** VIA Port A (`ORA`) drives the MC1408 8-bit bipolar DAC (wired
  directly to the X integrator and to the CD4052B multiplexer). Port B selects the sample-and-hold
  channel (`Y`, `offset`, `Z`, `audio`), drives `~RAMP` (`PB7`, overridden by Timer 1 when
  `ACR` bit 7 is set), `CA2` drives `~ZERO`, and `CB2` (driven by Shift Register Modes 4–6 or
  `PCR`) drives `~BLANK`.
- **VIA ↔ AY-3-8912 & Controllers:** VIA `PB3` (`BC1`) and `PB4` (`BDIR`) latch/read/write PSG
  registers over Port A; AY-3-8912 Port A (`R14`) reads the 8 active-LOW controller buttons. VIA
  `PB5` reads the analog comparator comparing the selected joystick potentiometer against the DAC.
- **Interrupts:** VIA `IFR & IER & 0x7F` drives the MC6809 `IRQ` line. There is no DMA or wait
  state stalling the CPU.

## Lazy catch-up

During ROM and RAM instructions, `Via`, `VectorDisplay`, and `Audio` are left untouched while
`console.cycle` advances. Catch-up runs only when:

1. the CPU reads or writes a VIA register (`$D000–$D7FF`),
2. `console.cycle >= next_irq_cycle` (the earliest cycle an enabled VIA timer/SR IRQ could assert),
3. a built-in EXEC routine traps and accesses hardware, or
4. the 30,000-cycle frame ends.

Inside `Via::tick(delta)`, the elapsed interval is split at exact `T1`, `T2`, and `SR` event edges
so lazy catch-up produces bit-identical timers, vector segments, raster text dots, and audio
samples compared to single-cycle stepping.

## Pictures, sound, and savestates

- **Picture:** `480 × 640` (exact 3:4 portrait aspect ratio; `own_screen: true` defaults the app
  to `Console` portrait aspect) deterministic P4 monochrome RGBA8888
  framebuffer (`framebuffer()`), plus a monochrome `u8` `intensity_buffer()` that `vexemu-overlays`
  blends cleanly in `apps/vexemu` when the player selects an overlay.
- **Sound:** 44,100 Hz interleaved stereo `i16` samples (`audio_samples()`), 882 stereo frames per
  50 Hz frame.
- **Savestates:** `forge-state` versioned sections (`VEXM` v1 containing `6809` v1, `VIA6` v1,
  `VECT` v1, `AUDI` v1, RAM, input, and cycle counters), validated before replacing live state.
