# Features

vexemu implements the
[base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base) shared by
emuforge emulators alongside GCE Vectrex hardware emulation. **State** is *done*, *started*,
*planned*, or *not for this console* with the reason.

## The base

| Feature | State |
|---|---|
| Standalone app, `--control`, `--core`, dual-export libretro + `forge-c` (`emuforge.h`) | done |
| Zero-import WebAssembly core (`apps/vexemu-wasm`) | done: emits `VEC1` GPU vector packets for host WebGPU/WebGL2 scaling and bloom via `emuforge-gpu.mjs` (skipping CPU rasterization), with automatic CPU RGBA8888 fallback |
| Streaming from a server | done: with **GPU vectors** on, `extras/gpu-vectors` hands a streaming host (`emuserver-session`) each frame as a Linux dmabuf (`forge-c` 0.4 `show_dmabuf`), drawn at the stream's size, which it encodes without reading pixels back |
| Boot directly from cartridge image (`.vec`, `.bin`, `.rom`, `.zip`) without GCE EXEC ROM | done |
| Shared `forge-app` menu overlay: pause, savestates, controls, settings, reset, quit | done |
| Window, fullscreen, 3:4 portrait aspect ratio, integer scaling, VSync, FPS display, screenshots | done |
| Audio output (44,100 Hz stereo) and volume control | done |
| Up to two gamepads (analog stick + D-pad + 4 buttons + Start), hot-plugged, and keyboard port 1 | done |
| Standard emuforge button mapping, customizable in menu | done |
| Console saves | not for this console: retail Vectrex cartridges have no battery-backed save RAM |
| Ten savestate slots with thumbnails, `--state` boot, and 1 KiB system RAM inspection hook | done |
| Settings persisted between runs and applied live | done ([Using vexemu](using.md#settings)) |
| Rewind and fast forward | done |
| 3D picture options, widescreen, rumble, disc speed, CPU back end | not for this console: 2D portrait analog vector CRT cartridge console |

## The console's hardware

| Hardware | State |
|---|---|
| Cartridge files (`.vec`, `.bin`, `.rom`, headerless; `.zip` via `forge-app`) | done |
| Timing standard (1.5 MHz E-clock, 50 Hz nominal refresh; hardware-identical worldwide) | done |
| Motorola MC68A09 CPU (`vex-m6809`, Pages 1 to 3, all indexed modes, interrupts, `CWAI`/`SYNC`) | done |
| MOS 6522 VIA + CD4052B analog multiplexer (`T1`, `T2`, `SR`, `PB7` ramp, `PB5` comparator) | done |
| Continuous 1.5 MHz analog X/Y CRT deflection integrators and P4 white-phosphor `480x640` rasterizer | done |
| GI AY-3-8912 PSG (`forge-ym2149`) + external CD4052B audio DAC | done |
| Standard cartridges up to 32 KiB (`$0000..$7FFF`) and 64 KiB `PB6`-bankswitched cartridges | done |
| Two 4-button analog-joystick controllers (Ports 1 and 2) with `Analog` / `Digital` mode setting | done |
| Built-in EXEC BIOS replacement (`$F000..$FFFF`, omitting copyrighted *Mine Storm*) | done |
| Light Pen accessory | planned |
| 3D Imager color shutter wheel accessory | planned |

## Extras

[Extras](https://github.com/emuforge/harness/blob/main/guides/commandments.md#extras) are optional
crates outside the pure core, built by default in `apps/vexemu` behind removable Cargo features:

| Extra | Cargo feature | State |
|---|---|---|
| Screen overlays (`extras/overlays`, `.svg`, `.png`, `.ovr` from `<data_dir>/overlays/`, per-game selection and `25%` to `100%` opacity) | `overlays` | done (enabled in standalone and libretro; in WebAssembly, `emuforge-gpu.mjs` decodes `.svg`/`.png`/`.ovr` natively on the browser GPU so `vexemu.wasm` stays lean) |
| Vulkan GPU vector renderer (`extras/gpu-vectors`, anti-aliased `MAX`-blended `VectorSegment` beams at native viewport resolution + native SVG overlay compositing + zero-copy presentation on Linux, Android, and macOS, and dmabufs for a streaming host) | `gpu-vectors` | done (standalone app and libretro/`forge-c` core; defaults to `Off`) |
| CRT vector tuning (`forge-extra-phosphor` + scaled rasterizer: `Phosphor persistence`, `Line brightness` 1 to 9, `Bloom glow` Off/Low/Medium/High, `Software render scale` 1x to 3x) | `vector_tuning` | done (enabled in standalone, libretro, and WebAssembly; zero-cost at stock defaults) |
