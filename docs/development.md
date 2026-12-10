# Development

You need the Rust toolchain that `rust-toolchain.toml` names.

```bash
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; run before every push
tools/check.sh clippy   # one part: format, clippy, tests, licenses, or markdown
```

`tools/check.sh` also needs two tools:

```bash
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

## Playing (`apps/vexemu`)

```bash
cargo run --release -p vexemu -- /path/to/game.vec
```

- **Formats:** `.vec`, `.bin`, `.rom` (and `.zip` archives via `forge-app`).
- **Default controls:** Left analog stick / D-pad / arrows / W A S D for the joystick;
  west (`Button 1`), north (`Button 2`), south (`Button 3`), east or Start/Enter (`Button 4`).
- **Overlays (`extras/overlays`) and GPU vectors (`extras/gpu-vectors`):** Enabled by default via
  Cargo features (`default = ["activity", "overlays", "gpu-vectors"]`). Drop `.svg`, `.png`, or
  `.ovr` (540-wide ABGR4444) files into the `overlays/` folder inside the app's data directory and
  choose **Settings → Overlay** in the menu (`F1` / `Esc`); each game's choice is remembered per
  game. Enable **Settings → GPU vectors** for native-resolution Vulkan vector rendering. Build
  without extras via:

  ```bash
  cargo check -p vexemu --no-default-features
  ```

- **Libretro and WebAssembly:**

  ```bash
  cargo build --release -p vexemu-libretro
  cargo build --release --target wasm32-unknown-unknown -p vexemu-wasm
  ```

## Without a window (`apps/vexemu-dev`)

Headless developer CLI for running cartridges, verifying determinism/savestates, capturing `.ppm`
screenshots, and profiling:

```bash
cargo run --release -p vexemu-dev -- run /path/to/game.vec --frames 180 --press-b4 --screenshot out.ppm
cargo run --release -p vexemu-dev -- run /path/to/game.vec --frames 180 --us --ram --exec-calls
cargo run --release -p vexemu-dev -- verify /path/to/game.vec --frames 120
cargo run --release -p vexemu-dev -- reload /path/to/game.vec --frames 120
```

### Firmware boundary comparison (`--features firmware`)

For developers with a dump of their own console's 8 KiB EXEC ROM (`guides/firmware.md`). The
`firmware` Cargo feature exists only in `apps/vexemu-dev`, is off by default, and is never part of
published or measured builds:

```bash
cargo run --release -p vexemu-dev --features firmware -- \
  compare /path/to/game.vec --firmware /path/to/exec.bin --frames 1050 --detail 4
```

Optional `--only HEX` filters detailed output to one EXEC entry address (e.g. `--only F61F`).
Results published to `vexemu-compatibility` never use `--firmware`.

## The lab (`apps/vexemu-lab`)

Unattended compatibility runner built on `forge-sweep` (uses pure monochrome `vexemu-core` with no
overlay extra). Titles in `apps/vexemu-lab/games.tsv` are identified by the lowercase SHA-1 of the
raw cartridge ROM bytes (release `0`).

```bash
cargo run --release -p vexemu-lab -- steady /path/to/game.vec
cargo run --release -p vexemu-lab -- identify /path/to/game.vec
cargo run --release -p vexemu-lab -- sweep /path/to/vectrex-roms
cargo run --release -p vexemu-lab -- summary
```

## This documentation

It is the Markdown in `docs/`, and `emuforge.org` renders the pages. `forge-docs check .` (run by
`tools/check.sh`) validates every page and link.
