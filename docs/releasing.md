# Releasing

What the repository's workflows build, and where every artifact ends up.

## Pre-releases and stable releases

A push to `main` runs `.github/workflows/ci.yml`, which calls `emuforge/forge`'s shared
`emulator.yml` and `emulator-release.yml` workflows. When every job passes, it publishes a GitHub
pre-release named by the commit's short hash (filename prefix `vexemu-<commit>`). Pushing a version
tag (such as `0.1.0` or `v0.1.0`) publishes a stable release with clean filenames (prefix `vexemu`).

Release notes come from the annotated tag's message (populated from [Releases](releases.md) by
`./harness release`) or the commit message for pre-releases, followed by the CI report.

Published files (with `<prefix>` = `vexemu-<commit>` on `main` or `vexemu` on a stable tag):

| File | What |
|---|---|
| `<prefix>-x86_64-linux-glibc.AppImage`, `.tar.gz` | Standalone Linux x86-64 app (glibc 2.28+) |
| `<prefix>-x86_64-linux-lab.tar.gz` | Compatibility lab (`vexemu-lab`) for Linux x86-64 glibc |
| `<prefix>-x86_64-linux-libretro.zip` | Dual-export libretro / `forge-c` core (`vexemu_libretro.so` + `.info`) for Linux x86-64 glibc |
| `<prefix>-aarch64-linux-glibc.AppImage`, `.tar.gz` | Standalone Linux arm64 app (glibc 2.28+) |
| `<prefix>-aarch64-linux-lab.tar.gz` | Compatibility lab (`vexemu-lab`) for Linux arm64 glibc |
| `<prefix>-aarch64-linux-libretro.zip` | Dual-export libretro / `forge-c` core (`vexemu_libretro.so` + `.info`) for Linux arm64 glibc |
| `<prefix>-x86_64-linux-musl.AppImage`, `.tar.gz` | Standalone Linux x86-64 app (musl / Alpine) |
| `<prefix>-x86_64-linux-musl-lab.tar.gz` | Compatibility lab (`vexemu-lab`) for Linux x86-64 musl |
| `<prefix>-x86_64-linux-musl-libretro.zip` | Dual-export libretro / `forge-c` core (`vexemu_libretro.so` + `.info`) for Linux x86-64 musl |
| `<prefix>-aarch64-linux-musl.AppImage`, `.tar.gz` | Standalone Linux arm64 app (musl / Alpine) |
| `<prefix>-aarch64-linux-musl-lab.tar.gz` | Compatibility lab (`vexemu-lab`) for Linux arm64 musl |
| `<prefix>-aarch64-linux-musl-libretro.zip` | Dual-export libretro / `forge-c` core (`vexemu_libretro.so` + `.info`) for Linux arm64 musl |
| `<prefix>-universal-macos.zip` | Universal macOS app (`vexemu.app`, arm64 + x86-64) |
| `<prefix>-universal-macos-libretro.zip` | Universal macOS libretro / `forge-c` core (`vexemu_libretro.dylib`, `.info`, `install-retroarch.command`) |
| `<prefix>-arm64-ios.ipa` | Unsigned/ad-hoc iOS arm64 IPA for sideloading |
| `<prefix>-arm64-ios-core.zip` | iOS arm64 `forge-c` framework (`vexemu_core.framework`) |
| `<prefix>-x86_64-windows.zip` | Portable Windows x86-64 app (`vexemu.exe`, static MSVC CRT, bundled `vexemu_libretro.dll`) |
| `<prefix>-x86_64-windows-libretro.zip` | Windows x86-64 libretro / `forge-c` core (`vexemu_libretro.dll`, `.info`, `install-retroarch.bat`) |
| `<prefix>-arm64-android.apk` | Signed Android arm64 APK |
| `<prefix>-arm64-android-libretro.zip` | Android arm64 libretro / `forge-c` core (`vexemu_libretro_android.so` + `.info`) |
| `<prefix>-wasm32.zip` | Zero-import WebAssembly bundle (`vexemu.wasm`, `vexemu.json`, `emuforge-wasm.mjs`, `emuforge-gpu.mjs`, `emuforge-wasm.d.ts`) |
| `SHA256SUMS` | SHA-256 checksums for all artifacts above |
| `ci-report.json` | CI job outcomes and timings (added after publish, not in `SHA256SUMS`) |

Every published artifact carries a GitHub build provenance attestation:

```sh
gh attestation verify <file> --repo emuforge/vexemu --signer-repo emuforge/forge
```

`vexemu --version` prints the version and commit/tag label the binary was built from.

## Platform build details

- **Linux (`x86_64` and `aarch64`, glibc and musl):** glibc builds compile inside `forge`'s
  `manylinux_2_28` container (verified against glibc 2.28 symbol bounds); musl builds compile inside
  `forge`'s Alpine 3.21 container with dynamic musl linking (`-C target-feature=-crt-static`) and
  zero glibc dependencies.
- **macOS (`universal`):** Built on `macos-15` for both `aarch64-apple-darwin` and
  `x86_64-apple-darwin` via `forge/release/build-macos.sh`, lipo-joined, ad-hoc signed, and
  verified with `codesign --verify --deep --strict` and `--install-libretro`.
- **iOS (`arm64`):** Built on `macos-15` for `aarch64-apple-ios` via `forge/release/build-ios.sh`,
  producing an `.ipa` and `vexemu_core.framework`.
- **Windows (`x86_64`):** Built on `windows-latest` via `forge/release/build-windows.sh` with
  static MSVC CRT linking (`+crt-static`) and `--install-libretro` smoke tests.
- **Android (`arm64`):** Built via `forge/release/build-android.sh` and signed on `main` and
  version tags with the organization keystore.
- **WebAssembly (`wasm32`):** Built via `forge/release/build-wasm.sh` (`wasm32-unknown-unknown`,
  `wasm-opt -O3`) and smoke-tested under Node.js for zero host imports.

## Local release builds

From a checkout with a sibling `../forge` checkout (Linux builds require Docker or Podman):

```sh
../forge/release/build-linux.sh .
../forge/release/check-linux.sh vexemu target/release-linux/dist "$(git rev-parse --short=7 HEAD)-local"

LIBC=musl ../forge/release/build-linux.sh .
LIBC=musl ../forge/release/check-linux.sh vexemu target/release-linux-musl/dist "$(git rev-parse --short=7 HEAD)-local"

../forge/release/build-wasm.sh .
```

On macOS:

```sh
../forge/release/build-macos.sh .
../forge/release/build-ios.sh .
```

## Workflows

| Workflow | Runs on | Does |
|---|---|---|
| `ci.yml` | pull requests, pushes to `main`, version tags (`[0-9].*`, `v[0-9].*`) | Calls `emuforge/forge`'s `emulator.yml` (rustfmt, clippy, workspace tests, bins, `forge-docs check`, `cargo-deny`) and `emulator-release.yml` (Linux x86-64/arm64 glibc + musl, macOS universal, iOS arm64, Windows x86-64, Android arm64, WebAssembly, and GitHub release publishing) |
| `report.yml` | completion of `ci.yml` | Calls `emuforge/forge`'s `build-report.yml` to attach `ci-report.json`, post a Discord build notification, and dispatch refreshes of `hub`, `wasmemu`, and `emuforge.org` |
