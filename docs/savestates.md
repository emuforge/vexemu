# Savestates

vexemu supports deterministic full-machine savestates for GCE Vectrex cartridges, exposed through
`Console::save_state` and `Console::load_state` (`crates/vexemu-core/src/lib.rs`). The standalone
app provides ten slots per game (`F2` save, `F4` load, `F6`/`F7` select slot) with thumbnail
images, rewind buffering, and `--state N|FILE` boot support.

## File format and sections

When written to disk by `forge-app`, raw core state bytes are wrapped by `forge_state::pack`:

- **Magic:** 8-byte header `EMUFORG\x01`.
- **Wrapper section:** `FILE` (version 1) containing the emulator name (`"vexemu"`), the cartridge's
  SHA-1 ID, and a 64-bit FNV-1a checksum of the raw core payload.
- **Core payload:** Uncompressed little-endian unpadded `forge-state` stream framed into nested
  sections starting with top-level `VEXM`:

| Order | Tag | Nesting | Version | Owning crate | Contents |
|---|---|---|---|---|---|
| 1 | `VEXM` | Top-level | 1 | `vexemu-core` | Outer machine container; wraps sections 2 through 5 plus 1 KiB `ram` (`$C800..$CBFF`), latched `input` (two `Controller` structs), `cycle`, `synced_cycle`, and `next_irq_cycle` |
| 2 | `6809` | Inside `VEXM` | 1 | `vex-m6809` | `A`, `B`, `X`, `Y`, `U`, `S`, `PC`, `DP`, `CC`, `nmi_armed`, `nmi_latched`, `nmi_line`, `irq_line`, `firq_line`, `cwai`, `sync` |
| 3 | `VIA6` | Inside `VEXM` | 1 | `vexemu-core` | MOS 6522 VIA registers (`orb`, `ora`, `ddrb`, `ddra`, `t1c`, `t1l`, `t1_active`, `t1_pb7`, `t2c`, `t2ll`, `t2_active`, `sr`, `sr_bits_left`, `sr_timer`, `sr_cb2`, `acr`, `pcr`, `ifr`, `ier`) and CD4052B analog sample-and-hold latches (`y_sh`, `offset_sh`, `z_sh`, `audio_sh`) |
| 4 | `VECT` | Inside `VEXM` | 1 | `vexemu-core` | Integrator beam coordinates (`x`, `y`), current frame `VectorSegment` list (capped at 65,536 entries on load), and the `480x640` monochrome phosphor `intensity` buffer |
| 5 | `AUDI` | Inside `VEXM` | 1 | `vexemu-core` | Inline `forge-ym2149` AY-3-8912 PSG state (16 registers, prescaler, tone/noise/envelope counters, 17-bit LFSR, I/O ports), `latched_reg`, `dac_level`, `sample_acc`, and DC-blocker state (`dc_prev_in`, `dc_prev_out`) |

Not stored in savestates: the read-only cartridge ROM and built-in EXEC ROM (the matching game
must already be loaded), the derived P4 RGBA8888 `framebuffer` and sparse `lit_pixels` index list
(rebuilt cleanly from `intensity` on load), and transient per-frame audio output buffers.

## Save and load protocol

- **Saving:** `Console::save_state` flushes lazy VIA/vector (`sync_peripherals`) and PSG
  (`sync_audio`) catch-up before serializing so `cycle == synced_cycle == audio_synced_cycle`.
- **Loading (atomic clone-and-swap):**
  1. In the standalone app, `forge_state::unpack` validates `EMUFORG\x01`, `"vexemu"`, the
     cartridge SHA-1, and the FNV-1a checksum before calling `Console::load_state`.
  2. `Console::load_state` clones `self` into a temporary `probe` and deserializes into it so any
     corrupt, truncated, or mismatched stream leaves the running console untouched.
  3. On load, `VectorDisplay` rebuilds `framebuffer` (via `P4_LUT`) and `lit_pixels` from the
     restored `intensity` buffer, and `Console` sets `audio_synced_cycle = cycle`.
  4. Only after `io.failed()` is `None` does `*self = probe` commit. In `apps/vexemu`, optional
     `ScaledRasterizer` and `PhosphorFilter` persistence buffers are reset cleanly on load.

## Versioning and compatibility rules

- **Section versions:** Every section (`VEXM`, `6809`, `VIA6`, `VECT`, `AUDI`) is version 1.
  Future fields append at the end of a section under a new version number while preserving
  backward-compatible deserialization of version 1.
- **Verification:** `vexemu-dev verify`, `vexemu-dev reload`, `vexemu-lab steady`, and unit tests
  in `crates/vexemu-core/src/lib.rs` assert bit-exact determinism across save/load round-trips.

## Limitations

- **Front-end extra state:** Selected overlay, overlay opacity, Vulkan GPU vector mode, phosphor
  persistence filter history, line brightness, bloom glow, and software render scale live in
  `apps/vexemu` rather than inside the core savestate.
- **Cartridge matching:** States are bound to the loaded cartridge's SHA-1 and refuse to load on a
  different ROM.
