<p align="center">
  <img src="assets/logo/vexemu-text.svg" alt="vexemu" width="420">
</p>

A GCE Vectrex emulator core in Rust, part of [emuforge](https://emuforge.org).

Our own implementation, written from public hardware documentation and tests, with a built-in
EXEC BIOS replacement so only a game cartridge is needed. See `docs/status.md` for what works.

- **Documentation:** <https://emuforge.org/emulators/vexemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/vexemu/compatibility/>
- **All-in-one app:** [emuforge](https://emuforge.org/frontend/) runs vexemu and every other emuforge core on Linux, macOS, Windows, Android, and iOS.
- **Self-hosted library:** [emuserver](https://emuforge.org/server/) serves your games in any browser, streams GPU vectors from your server with zero-copy DMA-BUF encoding, and syncs saves with the emuforge app.
- **In the browser:** [wasmemu](https://emuforge.org/web/) embeds the vexemu WebAssembly core (with WebGPU/WebGL2 `VEC1` vector rendering and CRT bloom) via hosted `stable` and `nightly` channels.
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

vexemu builds on public hardware research credited in `ATTRIBUTION.md`. You need your own games.
None are here, and please do not ask for any.

MPL-2.0 (`COPYING`).
