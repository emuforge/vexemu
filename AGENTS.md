# vexemu: rules for agents and humans

vexemu is a GCE Vectrex emulator core in Rust, part of
[emuforge](https://emuforge.org). Start from the
[harness](https://github.com/emuforge/harness): it has
[the ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md)
that every core keeps, the
[spec](https://github.com/emuforge/harness/blob/main/guides/spec.md) every
emulator meets, the
[rules](https://github.com/emuforge/harness/blob/main/guides/rules.md), how an
emulator is
[written from scratch](https://github.com/emuforge/harness/blob/main/guides/from-scratch.md),
[how firmware is replaced](https://github.com/emuforge/harness/blob/main/guides/firmware.md),
and how
[cores and front ends](https://github.com/emuforge/harness/blob/main/guides/frontends.md)
work together. They all hold here. MUST, SHOULD and MAY are used as in RFC 2119.

- **From-scratch boundary (MPL-2.0):** vexemu is our own implementation, written from public
  hardware documentation, chip data sheets, tests, and black-box game observations. **Do NOT read
  the source code of any other Vectrex or 6809 emulator** (VecX, ParaJVE, Vide, MAME, etc., in any
  language or HDL), and **do NOT read disassemblies or listings of GCE's EXEC ROM**.
- Keep all of `docs/` (`overview.md`, `README.md`, `using.md`, `status.md`, `features.md`,
  `development.md`, `releasing.md`, `releases.md`, `architecture.md`, `performance.md`,
  `savestates.md`, `how-it-was-made.md`, `hw/*.md`, and `ROADMAP.md`) in sync with code changes in
  the same piece of work (no HTML, no em dashes, no per-game compatibility counts, verified with
  `forge-docs check .`). Always update `docs/releases.md` on `main` before cutting a version tag.
- `ATTRIBUTION.md` records every public source and tool used.

## Code

- Every crate has `#![forbid(unsafe_code)]`. A crate that cannot is named here,
  with the reason (`apps/vexemu` uses `#![deny(unsafe_code)]` only for Android's `#[unsafe(no_mangle)]`
  `android_main`; `extras/gpu-vectors` uses `unsafe` for Vulkan FFI via `ash` and Unix FD export),
  and each `unsafe` block says why it is sound.
- `crates/vexemu-core` is a pure, deterministic, stepped core with no window, sound device,
  gamepad, thread, file I/O, or front-end code. It has no dependency on any extra.
- `extras/overlays` (`vexemu-overlays`) and `extras/gpu-vectors` (`vexemu-gpu-vectors`) are
  owner-added extras: both are workspace members enabled in `apps/vexemu` and `apps/vexemu-libretro`
  by default behind the `overlays` and `gpu-vectors` Cargo features (`vexemu-wasm` enables
  `vector_tuning` and emits `"VEC1"` GPU packets for browser-side rendering and overlays),
  defaulting to `None` / `Off` so standard measurements and `vexemu-lab` run with pure monochrome
  P4 CPU output and zero extra overhead.
- Savestates use `forge-state` with versioned sections and layout tests.
- Emulate the hardware. Never recognise a game in `crates/vexemu-core` to treat it specially.
- **What the console itself runs is ours.** Our built-in EXEC ROM replacement (`$F000–$FFFF`, plus
  clean boot/no-cartridge handling; built-in *Mine Storm* is omitted) is written in source from
  public documentation and observed cartridge calls. Every change to the EXEC replacement records
  what was seen in comments, commits, and `docs/hw/exec.md`.
- `//!` on every module and `///` on every public item. Comments say what is true now.

## Tests

- Named as a sentence that must be true. A fix has a test that fails without it.
  No test is weakened to make a check pass.
- Tests that need a person's own game pass, with a printed note, when it is not there.

## Working

- Commit each milestone as it is built (scaffold and license, CPU/bus, each hardware subsystem
  with its `docs/hw/` page, EXEC replacement, app/extras/lab/packages, game fixes, and each
  optimization pass) once its tests pass. Never squash into a single commit.
- `tools/check.sh` (format, clippy, tests, bins, licenses, markdown) MUST pass before every push.
  Say which checks ran, and which did not.
- No AI attribution lines in commits. No comparison with another project.
