# Using vexemu

How to run GCE Vectrex cartridges, configure analog or digital controls, use screen overlays,
Vulkan GPU vectors, and CRT vector tuning, manage savestates, and run vexemu across supported
platforms.

## Starting a game

vexemu opens headerless GCE Vectrex cartridge images in `.vec`, `.bin`, `.rom`, or `.zip` format
(standard 4 to 32 KiB ROMs and 64 KiB `PB6`-bankswitched ROMs). Your cartridge image is the only
file required: vexemu includes its own built-in EXEC BIOS replacement (`$F000..$FFFF`).

- **Graphical picker:** start `vexemu` with no arguments (from your desktop menu, Finder/Dock on
  macOS, or the app icon on Android/iOS) to open a native file picker.
- **Command line:**

```sh
vexemu path/to/game.vec [options]
```

Common command-line options (shared across `forge-app` emulators):

| Option | Effect |
|---|---|
| `--data-dir DIR` | Override the data folder (overlays, states, screenshots, settings) |
| `--fullscreen` | Start in fullscreen and save the setting |
| `--volume N` | Set output volume (`0` to `100`) for this run |
| `--state N\|FILE` | Start directly from savestate slot `0`..`9` or a `.state` file |
| `--log LEVEL` | Log verbosity: `off`, `error`, `warn`, `info` (default), `debug`, `trace` |
| `--frames N` | Exit after `N` frames (for automated runs) |
| `--screenshot-at N` | Save a screenshot at frame `N` |
| `--screenshot-dir DIR` | Directory for screenshots (default: `screenshots/` in the data folder) |
| `--control[=PATH]` | Open a local Unix control socket alongside the window |
| `--core` | Run headless-menu mode driven by JSON over stdin/stdout for a front end |
| `--install-desktop` | Install the Linux desktop entry and icon in `~/.local/share` |
| `--install-libretro [DIR]` | Install the bundled libretro core and `.info` file |
| `--version`, `--help` | Print build version/commit or command-line help |

## Controls

Up to two GCE Vectrex controllers (each with a 2-axis analog joystick and four pushbuttons `1` to
`4`) are supported via `gilrs` (hot-plugged at any time) and the keyboard on port 1. Every binding
can be customized from the menu's **Controls** page and is saved to `controls.txt`.

### Emulator hotkeys

| Key / Input | Action |
|---|---|
| `F1`, `Escape`, or gamepad Guide button | Open or close the menu (pauses the game) |
| `F2` / `F4` | Save / load state in the current slot |
| `F6` / `F7` | Previous / next savestate slot (`0` to `9`) |
| `F11`, `Alt+Enter`, or double-click | Toggle fullscreen |
| `F12` | Save a JPEG screenshot |
| Fast forward / Rewind | Shared `forge-app` controls configurable in the menu |

### Default Vectrex controller mapping

| Gamepad (by position) | Keyboard | Vectrex controller |
|---|---|---|
| Left analog stick | `W A S D` / Arrow keys | Analog X/Y joystick (`stick_left`/`stick_right`, `stick_down`/`stick_up`) |
| D-pad | Arrow keys | Digital joystick directions (`up`, `down`, `left`, `right`) |
| West / North / South / East | Configurable | `Button 1` / `Button 2` / `Button 3` / `Button 4` |
| Start | `Enter` | Aliases `Button 4` so Start/Enter naturally starts games |

## Settings

Press `F1`, `Escape`, or the gamepad Guide button in standalone mode to open the shared
`forge-app` mini-frontend pause menu. It supports gamepad, keyboard, mouse, and touch navigation
across 16 languages (matching the OS locale automatically), with DPI-aware landscape and portrait
layouts, ten savestate slot cards with thumbnails, and categorized display, audio, core, controls,
and touch settings.

The menu contains shared `forge-app` settings (Fullscreen, Aspect, Integer scaling, VSync, Show
FPS, Volume, Rewind) plus the Vectrex settings below (defined in `apps/vexemu/src/lib.rs`). Every
Vectrex setting applies immediately without resetting the game.

| Setting | Key | Values (default first unless noted) | Applies | Scope |
|---|---|---|---|---|
| Overlay *(extra)* | `overlay` | `None`, plus any `.svg`, `.png`, or `.ovr` file in `overlays/` | Immediately | Per-game |
| Overlay opacity *(extra)* | `overlay_opacity` | `25%` to `100%` in `25%` steps (default `100%`) | Immediately | Per-game |
| Joystick mode | `stick_mode` | `Analog`, `Digital` | Immediately | Global |
| GPU vectors *(extra; app, and a core streamed from a server)* | `gpu_vectors` | Off (default) / On | Immediately | Global |
| Phosphor persistence *(extra)* | `phosphor` | `Off`, `Simple (50%)`, `60% (Stella)`, `65%`, `75%`, `85%`, `95%` | Immediately | Global |
| Line brightness *(extra)* | `line_brightness` | `1` to `9` (`5 (Default)` default) | Immediately | Global |
| Bloom glow *(extra)* | `bloom_brightness` | `Off`, `Low`, `Medium`, `High` | Immediately | Global |
| Software render scale *(extra)* | `sw_render_scale` | `1x`, `2x`, `3x` | Immediately | Global |

Notes on settings:

- **Aspect ratio:** Defaults to the Vectrex CRT's exact 3:4 portrait aspect (`480 x 640` at `1x`).
- **Overlays (`overlays` feature):** Place your own `.svg`, `.png`, or `.ovr` (540-wide ABGR4444)
  files in `<data_dir>/overlays/` and pick one per game under **Settings > Overlay**. When
  **GPU vectors** is active, `.svg` overlays re-rasterize to the exact native viewport dimensions
  on resize.
- **GPU vectors (`gpu-vectors` feature):** Uses Vulkan (`ash`) to draw crisp anti-aliased
  `MAX`-blended beam segments directly from `vexemu-core`'s `VectorSegment` stream at native window
  viewport resolution, with zero-copy presentation on Linux (Vulkan-to-OpenGL sharing), Android
  (`AHardwareBuffer`), and macOS (`IOSurface` via MoltenVK) when supported. Streamed
  from an emuforge server, the GPU draws at the stream's size and hands each frame to the video
  encoder as a Linux dmabuf. Falls back cleanly to the CPU path if no Vulkan driver is available.
- **Vector tuning (`vector_tuning` feature):** Works across standalone, libretro, and WebAssembly;
  when at stock defaults (`Off` / `5 (Default)` / `Off` / `1x`), allocates zero extra buffers.

## Data directory and savestates

Default location: `$XDG_DATA_HOME/vexemu` (or `~/.local/share/vexemu`) on Linux, standard app data
paths on macOS/Windows, and app-private storage on Android/iOS.

- `overlays/`: player-supplied `.svg`, `.png`, and `.ovr` CRT color overlays.
- `states/<game id>/`: ten savestate slots (`slot0` to `slot9`) with thumbnails. Retail Vectrex
  cartridges have no battery-backed save RAM. See [Savestates](savestates.md) for format details.

## Platform notes and the emuforge ecosystem

- **Linux (x86-64 and arm64, glibc and musl):** AppImage and `.tar.gz` bundles (with optional Vulkan
  `gpu-vectors` and zero-copy Vulkan-to-OpenGL sharing), plus `vexemu-lab` and libretro archives.
- **macOS (universal: Apple silicon and Intel):** Unpack `vexemu.app` from the `.zip`. Pre-releases
  are ad-hoc signed; allow the app once in Privacy & Security or remove `com.apple.quarantine`.
  `vexemu.app` also bundles `libvexemu_libretro.dylib` for `--install-libretro`.
- **iOS (arm64):** Unsigned/ad-hoc `.ipa` for sideloading and `vexemu_core.framework` (`forge-c`
  core) in `*-arm64-ios-core.zip`.
- **Windows (x86-64):** Portable `.zip` with static MSVC CRT (`vexemu.exe` and
  `vexemu_libretro.dll`) plus a standalone libretro archive.
- **Android (arm64):** Install the signed `.apk`, or load `vexemu_libretro_android.so` from the
  Android libretro zip.
- **WebAssembly (`wasm32`) and [wasmemu](https://emuforge.org/web/):** Zero-import `vexemu.wasm`
  with `emuforge-wasm.mjs`, `emuforge-gpu.mjs` (WebGPU + WebGL2 hardware vector renderer for
  `"VEC1"` command packets, multi-pass CRT bloom, arbitrary display scaling, and browser-native
  `.svg`/`.png`/`.ovr` overlays), `vexemu.json`, and `emuforge-wasm.d.ts`, paired with `forge`'s
  shared `emuforge-worker.mjs` runtime and `wasmemu-ui.wasm` in-game overlay. Published
  automatically to the `stable` and `nightly` channels at `wasmemu.emuforge.org` for embedding with
  `<emuforge-player>` or bundling with `wasmemu-pack`.
- **[emuforge frontend](https://emuforge.org/frontend/):** Multi-system desktop and mobile app
  that fetches vexemu's SHA-256-verified `forge-c` core on demand and shares savestates with
  standalone builds.
- **[emuserver](https://emuforge.org/server/):** Self-hosted library server that plays your games
  in any browser via WebAssembly or streams Vulkan GPU vectors from the server (with Linux DMA-BUF
  zero-copy encoding), pairs with the emuforge app for native playback, and syncs savestates across
  devices.
- **Libretro and `forge-c` (`apps/vexemu-libretro`):** Dual-exports both standard libretro
  (`retro_*`) and emuforge's `forge-c` (`emuforge_*`) symbols (with `overlays`, `vector_tuning`,
  and `gpu-vectors`), embedded Vectrex controller SVG/layout, icon, and cartridge SHA-1/title
  identification.
