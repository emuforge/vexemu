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
  positive (`1..=127`), each constant-velocity interval emits a `VectorSegment` (including
  zero-length stationary dots for `Dot_d` / `Dot_List`). Negative Z values (`0x80–0xFF`) keep the
  beam dark.
- **Rasterization:** Integrator coordinates in `[-18,000, +18,000]` map to a **480 × 640** portrait
  framebuffer using deterministic fixed-point integer rasterization with a subtle 4-neighbor glow
  halo and per-frame phosphor persistence (`104 / 256` ≈ 41% retention at 50 Hz) to smooth 25–30 Hz
  vector lists.
- **Monochrome core + overlay plug point:** `vexemu-core` renders pure P4 cool-white phosphor into
  `framebuffer()` and exposes the monochrome `u8` `intensity_buffer()` so optional overlay extras
  (such as `extras/overlays`) can apply translucent plastic color filters without touching the core.
