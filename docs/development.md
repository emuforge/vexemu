# Development

You need the Rust toolchain named in `rust-toolchain.toml` (Rust 1.90+, edition 2024).

```sh
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; run before every push
tools/check.sh clippy   # one part: format, clippy, tests, bins, licenses, or markdown
```

`tools/check.sh` also uses two tools:

```sh
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

## Building apps and cores

```sh
# Standalone app (default features: activity, overlays, gpu-vectors, vector_tuning)
cargo run --release -p vexemu -- /path/to/game.vec

# Pure core app without optional extras
cargo check -p vexemu --no-default-features

# Dual-export libretro + forge-c core (overlays, vector_tuning, and gpu-vectors)
cargo build --release -p vexemu-libretro

# WebAssembly core (vector_tuning + VEC1 GPU command packets, no Vulkan)
cargo build --release --target wasm32-unknown-unknown -p vexemu-wasm
```

For controls, overlay placement, GPU vectors, vector tuning settings, and platform packaging, see
[Using vexemu](using.md) and [Releasing](releasing.md).

## Headless developer CLI (`apps/vexemu-dev`)

Headless CLI for running cartridges, verifying determinism and savestates, capturing `.ppm`
screenshots, and profiling:

```sh
cargo run --release -p vexemu-dev -- run /path/to/game.vec --frames 180 --press-b4 --screenshot out.ppm
cargo run --release -p vexemu-dev -- run /path/to/game.vec --frames 180 --us --ram --exec-calls
cargo run --release -p vexemu-dev -- verify /path/to/game.vec --frames 120 --out verify.bin
cargo run --release -p vexemu-dev -- core /path/to/game.vec --frames 120 --headless --out core.bin
cargo run --release -p vexemu-dev -- reload /path/to/game.vec --frames 120
```

### Firmware boundary comparison (`--features firmware`)

For developers with a dump of their own console's 8 KiB EXEC ROM
([firmware rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)). The
`firmware` Cargo feature exists only in `apps/vexemu-dev`, is off by default, and is never part of
published or measured builds:

```sh
cargo run --release -p vexemu-dev --features firmware -- \
  compare /path/to/game.vec --firmware /path/to/exec.bin --frames 1050 --detail 4 --only F61F
```

## The compatibility lab (`apps/vexemu-lab`)

Unattended compatibility runner built on `forge-sweep` (uses pure monochrome `vexemu-core` with no
extras). Titles in `apps/vexemu-lab/games.tsv` are identified by the lowercase SHA-1 of the raw
cartridge ROM bytes (release `0`).

```sh
cargo run --release -p vexemu-lab -- steady /path/to/game.vec
cargo run --release -p vexemu-lab -- identify /path/to/game.vec
cargo run --release -p vexemu-lab -- sweep /path/to/vectrex-roms
cargo run --release -p vexemu-lab -- summary
```

## Benchmarking and documentation

- **Benchmarks:** See [Performance](performance.md) for benchmark commands and optimization rules.
- **Rustdoc:** `cargo doc --workspace --no-deps` builds API docs locally (not published to the site).
- **Markdown docs:** Every page in `docs/` is validated by `forge-docs check .` (part of
  `tools/check.sh`).
