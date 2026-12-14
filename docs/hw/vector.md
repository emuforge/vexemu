# Analog Vector Display and Phosphor CRT

The GCE Vectrex uses a built-in 9-inch monochrome **P4 white-phosphor CRT** oriented vertically
in a **3:4 portrait** aspect ratio. Rather than scanning raster lines, the 6522 VIA drives analog
X and Y integrators that deflect the electron beam continuously across the tube.

## Integrator model (`crates/vexemu-core/src/vector.rs`)

- **Deflection:** While `~ZERO` (`CA2`) is inactive (`1`) and `~RAMP` (`PB7`) is active (`0`), the
  beam position integrates at 1.5 MHz E-clock resolution:
  - `x += (ora as i8 + offset_sh) * dt` (`+X` right)
  - `y += (y_sh + offset_sh) * dt` (`+Y` up)
- **Zeroing:** While `~ZERO` is active (`0`), `(x, y)` returns to screen center `(0, 0)`.
- **Blanking and intensity:** While `~BLANK` (`CB2`) is active (`1`) and the Z-axis latch `z_sh` is
  positive (`1..=127`), each constant-velocity interval emits a `VectorSegment` (`x0`, `y0`, `x1`,
  `y1`, `intensity`), including zero-length stationary dots for `Dot_d` / `Dot_List`. Negative Z
  values (`0x80..0xFF`) keep the beam dark.
- **Coordinate space and rasterization:** Integrator coordinates in `[-18,000, +18,000]`
  (`MAX_COORD = 18_000`) map to a **480 x 640** portrait framebuffer using deterministic
  fixed-point integer rasterization with a subtle 4-neighbor glow halo and per-frame phosphor
  persistence (`104 / 256` = ~41% retention at 50 Hz) to smooth 25 to 30 Hz vector lists. Only
  non-zero pixels tracked in `lit_pixels` are decayed each frame.

## Monochrome core and visual extra plug points

`vexemu-core` always produces pure monochrome P4 cool-white output and exposes three read-only
views so optional extras plug in cleanly outside the core:

- **`framebuffer()`:** `480 x 640` RGBA8888 P4 white-phosphor picture used at stock defaults.
- **`intensity_buffer()`:** Monochrome `u8` buffer (`480 x 640`) consumed by `extras/overlays`
  (`vexemu-overlays`) to modulate translucent `.svg`, `.png`, or `.ovr` color overlays accurately.
- **`vector_segments()`:** Exact frame list of `VectorSegment` spans consumed by
  `extras/gpu-vectors` (Vulkan native-viewport anti-aliased beam rendering) and `apps/vexemu`'s
  `ScaledRasterizer` (`2x` / `3x` integer-upscaled software rendering in `vector_tuning`).

## Sources and known simplifications

- **Sources:** Public GCE Vectrex hardware and CRT deflection documentation.
- **Simplifications:** Analog non-idealities (integrator drift, capacitor leakage, phosphor
  burn-in, and DAC slew-rate nonlinearities) are simplified to ideal integer integration.
