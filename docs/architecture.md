# Architecture

How vexemu is structured, which clocks drive it, what order work runs in every frame, how its
processors and chips communicate, and how the core plugs into front ends and extras.

## Workspace layout

| Crate / App | Layer | Role |
|---|---|---|
| `crates/vex-m6809` | CPU | Standalone Motorola MC68A09 CPU core (`#![forbid(unsafe_code)]`, `forge-state` `6809`), communicating solely through the `Bus` trait (`read`, `fetch`, `write`, `idle`) |
| `crates/vexemu-core` | Machine | Pure, deterministic stepped Vectrex console: memory bus, cartridge loader (`cartridge.rs`), MOS 6522 VIA + CD4052B analog mux (`via.rs`), analog CRT integrators and P4 phosphor rasterizer (`vector.rs`), GI AY-3-8912 PSG via `forge-ym2149` + external audio DAC (`audio.rs`), controller inputs (`input.rs`), and clean-room EXEC BIOS replacement (`exec.rs`) |
| `extras/overlays` | Extra | Optional pluggable CRT overlay extra (`vexemu-overlays`): loads player-supplied `.svg`, `.png`, and `.ovr` (540-wide ABGR4444) overlays from `overlays/` with per-game selection and opacity |
| `extras/gpu-vectors` | Extra | Optional pluggable Vulkan GPU vector renderer (`vexemu-gpu-vectors`): draws anti-aliased `MAX`-blended `VectorSegment` beams at exact window viewport resolution with native-resolution overlay compositing, zero-copy Vulkan-to-OpenGL sharing on Linux, `forge-gpu-picture` zero-copy frames on Android (`AHardwareBuffer`) and macOS (`IOSurface`), and Linux dmabufs for a host that streams the game |
| `apps/vexemu` | Front end | Standalone desktop/mobile `forge-app` shell (`default = ["activity", "overlays", "gpu-vectors", "vector_tuning"]`), button/axis mapping, `Joystick mode`, `ScaledRasterizer` / bloom / phosphor extras, and `CORE` / `EMULATOR` exports |
| `apps/vexemu-libretro` | Core ABI | Dual-export `cdylib` (`forge-libretro` `retro_*` + `forge-c` v0.4 `emuforge_*`) over `vexemu::CORE` (`overlays`, `vector_tuning` and `gpu-vectors` enabled) |
| `apps/vexemu-wasm` | Web | Zero-import `wasm32-unknown-unknown` core (`forge-wasm` over `vexemu::CORE`, `overlays` + `vector_tuning` enabled) |
| `apps/vexemu-lab` | QA | Headless `forge-sweep` compatibility lab (`vexemu-core` only, no extras active) |
| `apps/vexemu-dev` | Dev | Headless developer CLI (`run`, `verify`, `core`, `reload`, and opt-in `--features firmware` `compare` via `forge-firmware`) |

## Clocks and timing

The GCE Vectrex derives every digital clock from a single **6 MHz crystal** divided by 4:

| Clock domain | Divider | Frequency | Per frame (50 Hz) | Role |
|---|---|---|---|---|
| Master crystal | 1 | 6.000 MHz | 120,000 | Crystal oscillator |
| MC68A09 E-clock | / 4 | 1.500 MHz | 30,000 E-cycles | Lead clock (`666.67 ns` per cycle); drives bus reads, writes, and idle cycles |
| MOS 6522 VIA (`T1`, `T2`) | / 4 | 1.500 MHz | 30,000 ticks | Vector scale timer (`T1` -> `PB7` ramp) and 50 Hz refresh timer (`T2`) |
| VIA Shift Register (Mode 6) | / 8 | 750.0 kHz | 1 bit / 2 E-cycles | Drives `CB2` (`~BLANK`) for solid lines (`$FF`) and 5x7 raster text |
| Analog CRT integrators | / 4 | 1.500 MHz | Continuous | Integrates `(x, y)` whenever `~ZERO` is high and `~RAMP` is low |
| GI AY-3-8912 PSG (`forge-ym2149`) | / 4 | 1.500 MHz | 30,000 clocks | 8 clocks per half-step + external CD4052B audio DAC |
| Host audio output | - | 44,100 Hz | 882 stereo frames | Exact integer phase accumulator + deterministic DC-blocking high-pass filter |

## Frame execution order

`Console::step_frame(input)` advances one 30,000 E-cycle (50 Hz) frame deterministically:

1. **Begin frame:** Latches two-port `Input` (analog X/Y axes and 4 buttons per port), clears
   `audio` sample buffer, and begins a new `VectorDisplay` frame (decaying previous phosphor
   intensity by `104 / 256` and clearing `segments`).
2. **MC68A09 execution loop:** Runs instructions while `cycle < frame_end`:
   - `SystemBus` increments `cycle` by `1` on every `read`, `fetch`, or `write`, and by `n` on
     `idle(n)`.
   - Reads/writes to Cartridge ROM (`$0000..$7FFF`), 1 KiB RAM (`$C800..$CFFF`), and EXEC ROM
     (`$E000..$FFFF`) complete immediately with zero peripheral catch-up.
   - Any access to VIA space (`$D000..$D7FF`) flushes `Via::tick` (and `Audio` when PSG/DAC lines
     change) up to `cycle`, executes the register access, and recomputes `next_irq_cycle`.
   - Whenever `cycle >= next_irq_cycle`, flushes VIA timers/SR so `IFR & IER & 0x7F` updates the
     MC6809 `IRQ` line at the exact E-cycle.
   - When built-in EXEC is active (`!custom_exec`), trapping into `$F000..$FFFF` executes our
     clean-room EXEC routines against `Via`, `VectorDisplay`, `Audio`, and `RAM` directly.
3. **End-of-frame flush:** Flushes remaining VIA/vector and audio cycles up to `frame_end`,
   rasterizes the frame's `VectorSegment` list into the `480x640` P4 monochrome `framebuffer`
   (skipped when `apps/vexemu` renders directly via Vulkan `gpu-vectors` or `ScaledRasterizer` at
   `2x`/`3x`), and delivers 882 interleaved 44,100 Hz stereo `i16` audio frames.

## Subsystem interaction matrix

| Pair | Where they meet | Direction and synchronization |
|---|---|---|
| MC68A09 <-> Cartridge / RAM / EXEC | `$0000..$7FFF` cart, `$C800..$CFFF` 1 KiB RAM (mirrored), `$E000..$FFFF` EXEC ROM | Immediate 1 E-cycle accesses; VIA `PB6` selects Bank 0 (`1`) vs Bank 1 (`0`) on 64 KiB cartridges |
| MC68A09 <-> MOS 6522 VIA | `$D000..$D7FF` (16 registers mirrored every 16 bytes) and `/IRQ` (`IFR & IER & 0x7F`) | Lazy catch-up flushed to the exact E-cycle before every VIA access and at every `next_irq_cycle` deadline; no DMA or CPU wait states |
| VIA <-> Analog Vector Display | `ORA` (MC1408 8-bit bipolar DAC -> X & CD4052B mux), `PB0` (`~MUX_EN`), `PB1..2` (`SEL0..1`: Y/offset/Z/audio), `PB7` (`~RAMP`, driven by Timer 1 when `ACR` bit 7 = 1), `CA2` (`~ZERO`), `CB2` (`~BLANK`, driven by SR or `PCR`) | `Via::tick(delta, vector)` splits elapsed cycles at exact `T1`, `T2`, and `SR` transitions and emits piecewise-constant `VectorSegment` spans |
| VIA <-> GI AY-3-8912 & Buttons | Port A (`ORA`/`IRA`) gated by `PB3` (`BC1`) and `PB4` (`BDIR`); AY Port A (`R14`) carries 8 active-LOW controller buttons | Synchronous latch/read/write after catching up `Audio` to `cycle` |
| VIA <-> Analog Joysticks | `PB1..2` selects pot (`P1 X`, `P1 Y`, `P2 X`, `P2 Y`); `PB5` reads analog comparator (`pot > DAC`) | Instantaneous comparison on VIA Port B reads |
| Core <-> Visual Extras | `VectorDisplay::vector_segments()`, `intensity_buffer()`, and `framebuffer()` | Core produces pure P4 monochrome output; `extras/overlays`, `extras/gpu-vectors`, and `vector_tuning` consume those read-only views outside the core |

## Deferred work and invariants

- **Lazy VIA, vector, and audio catch-up:** During ROM and RAM instructions, `Via`, `VectorDisplay`,
  and `Audio` do not tick per cycle. `Via::tick(delta)` splits any elapsed span at exact `T1`,
  `T2`, and `SR` event edges so lazy catch-up produces bit-identical timers, vector segments,
  raster text dots, and audio samples compared to single-cycle stepping ([Performance](performance.md)).
- **Sparse phosphor decay (`lit_pixels`):** Instead of scanning all `480 x 640 = 307,200` pixels
  every frame to decay phosphor persistence, `VectorDisplay` maintains a compact index list of
  non-zero pixels and only decays and writes RGBA bytes for lit pixels.

## Savestates

Full machine state serializes into versioned `forge-state` sections (`VEXM`, `6809`, `VIA6`,
`VECT`, `AUDI`, all version 1) with atomic clone-and-swap validation. See
[Savestates](savestates.md) for the exact section table and load protocol.
