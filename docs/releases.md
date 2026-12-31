# Releases

Versioned release notes for vexemu. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/vexemu/compatibility/), never in release
notes.

## 0.1.3

WebGPU and WebGL2 `"VEC1"` browser vector rendering, Android and macOS zero-copy GPU vector
presentation, and shared `forge` runtime upgrades.

- **WebGPU and WebGL2 browser vectors (`vexemu-wasm`):** `vexemu-wasm` now emits `"VEC1"` GPU
  command packets for browser-side WebGPU/WebGL2 vector rendering, multi-pass CRT bloom, and native
  browser overlays, dropping unused WASM overlay dependencies for a smaller module.
- **Android and macOS GPU vector presentation and pacing:** GPU vectors now present directly via
  zero-copy/staged sharing on Android (`AHardwareBuffer`) and macOS (`IOSurface` via MoltenVK),
  alongside Android ADPF `APerformanceHint` frame-pacing hints.
- **Shared mini-frontend pause menu:** standalone builds on desktop and mobile now use `forge-app`'s
  in-game pause overlay with 16-language localization (matching OS locale automatically), DPI-aware
  landscape and portrait layouts, savestate slot cards with thumbnails, and mouse, keyboard,
  gamepad, and touch navigation.
- **Cross-platform savestates and `wasmemu`:** picks up `forge-state` / `forge-app` `EMUFORG`
  auto-unpack for cross-platform savestates, `forge`'s shared `emuforge-worker.mjs` runtime, 180 ms
  audio ring-buffer latency cap, `wasmemu-ui.wasm` overlay, and automatic publishing to
  `wasmemu.emuforge.org`'s `stable` channel.
- **Developer CLI, checks, and docs:** fixed `vexemu-dev --help` to exit cleanly with status 0,
  added the `bins` smoke test to `tools/check.sh`, and upgraded documentation across the full
  emuforge ecosystem (`emuforge` frontend, `emuserver`, and `wasmemu`).

## 0.1.2

The same emulation as 0.1.1, with its GPU vectors in a game streamed from an emuforge server.

- **Streaming from a server:** with **GPU vectors** on, the GPU draws the vectors at the stream's size and
  hands each frame to the video encoder as a Linux dmabuf, without reading it back. The core that the
  server streams now has the GPU renderer, which only the app had before.
- **For front ends:** core interface 0.4 (`Screen::accepts_dmabuf` and `show_dmabuf`).

## 0.1.1

The same emulation as 0.1.0, with the newer shared app and core interface from `forge`.

- **Smaller downloads:** the Linux programs, libraries and AppImages have no debug information. CI keeps
  it apart, for reading crash reports.
- **Every button has a default key,** also one that a gamepad does not have.
- **For front ends:** core interface 0.3. A page is told the exact shape of the picture, so a game in a
  browser looks as it does in the app.
- **The app** looks at gamepads less often while there is none, which uses less of the processor.

## 0.1.0 - Alpha baseline

First alpha baseline release of vexemu, a GCE Vectrex emulator core written from public hardware
documentation, chip data sheets, and tests in pure Rust under MPL-2.0.

### Supported console and formats

- **GCE Vectrex:** raw headerless `.vec`, `.bin`, `.rom`, and `.zip` cartridge images, including
  standard 4 to 32 KiB ROMs (`$0000..$7FFF` with power-of-two mirroring) and 64 KiB
  `PB6`-bankswitched cartridges.
- **Built-in EXEC BIOS replacement (`$F000..$FFFF`):** No external GCE EXEC ROM is needed; vexemu
  implements the public EXEC entry points, 5x7 raster font, sine/cosine and 12-TET note tables,
  and system RAM conventions from scratch (omitting copyrighted built-in *Mine Storm*).

### Published platforms and packaging

- **Linux:** x86-64 and arm64, both glibc 2.28+ and Alpine/musl (`AppImage`, `.tar.gz`,
  `vexemu-lab`, and dual-export libretro / `forge-c` archives).
- **macOS:** universal (`arm64` + `x86_64`) `.app` bundle and universal libretro / `forge-c` core.
- **iOS:** arm64 `.ipa` for sideloading and `vexemu_core.framework` (`forge-c`).
- **Windows:** portable x86-64 `.zip` (static MSVC CRT) and standalone libretro / `forge-c` core.
- **Android:** signed arm64 `.apk` and libretro / `forge-c` core.
- **WebAssembly:** zero-import `wasm32` bundle (`vexemu.wasm`, `vexemu.json`, `emuforge-wasm.mjs`,
  `emuforge-wasm.d.ts`).

### Hardware and core highlights

- Cycle-stepped Motorola MC68A09 CPU (`vex-m6809`, 1.5 MHz E-clock): Pages 1 to 3, all indexed
  modes, interrupts (`IRQ`/`FIRQ`/`NMI`), `CWAI`/`SYNC`, and exact bus/idle cycle accounting.
- MOS 6522 VIA (`$D000..$D7FF`) with CD4052B analog sample-and-hold multiplexer, Timers 1 and 2,
  `PB7` ramp output, Shift Register Modes 4 to 6, and `PB5` analog joystick comparator.
- Continuous 1.5 MHz analog X/Y beam integrators, stationary dots, and `480x640` portrait P4
  white-phosphor CRT rasterizer with deterministic phosphor persistence.
- GI AY-3-8912 PSG (`forge-ym2149`) plus CD4052B external audio DAC resampled to 44,100 Hz stereo,
  and two 4-button analog/digital controller ports.
- Versioned `forge-state` savestates (`VEXM`, `6809`, `VIA6`, `VECT`, `AUDI`), atomic
  clone-and-swap loading, ten savestate slots with thumbnails, and five bit-exact optimization
  passes.
- Core `Joystick mode` (`Analog`/`Digital`) setting plus default-built extras: `extras/overlays`
  (`.svg`, `.png`, `.ovr` per-game overlays with opacity control), `extras/gpu-vectors` (native
  viewport Vulkan vector beam renderer on desktop), and `vector_tuning` (`Phosphor persistence`,
  `Line brightness`, `Bloom glow`, and `1x` to `3x` `Software render scale`).

### Known limitations

- Cartridges calling internal helper addresses inside the omitted `$E000..$EFFF` built-in *Mine
  Storm* ROM region are not supported by the open-source EXEC replacement yet.
- 3D Imager color shutter wheel and Light Pen accessories are not yet emulated.
- Built-in EXEC `Init_Music_chk` (`$F687`), `Explosion_Snd` (`$F92E`), and `Random` (`$F517`) use
  clean-room implementations whose internal RAM state differs in detail from GCE's EXEC.
- Analog CRT non-idealities (integrator drift, phosphor burn-in, DAC slew rate) are simplified to
  ideal integer integration.

### Links

- [Using vexemu](using.md) | [Status](status.md) | [Features](features.md) |
  [Architecture](architecture.md) | [Savestates](savestates.md) | [Releasing](releasing.md) |
  [Attribution](../ATTRIBUTION.md)
- [Compatibility database](https://emuforge.org/emulators/vexemu/compatibility/)

## 0.0.1

Early development tag (`55b89b5`) introducing dual-exported `forge-c` v0.2 (`emuforge_*`) alongside
`retro_*` in `vexemu-libretro`, embedded Vectrex controller SVG/layout assets, and cartridge SHA-1
and header-title identification.
