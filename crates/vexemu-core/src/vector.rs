//! Vectrex analog CRT vector integrators and deterministic P4 phosphor rasterizer.
//!
//! The Vectrex draws directly with a magnetically deflected electron beam on a 9-inch vertical
//! monochrome CRT (P4 white phosphor, 3:4 portrait aspect ratio). The X and Y integrators
//! accumulate beam position at E-clock rate (`1.5 MHz`) whenever `~ZERO` is inactive and `~RAMP`
//! is active, emitting line segments (and stationary dots) whenever the beam is unblanked with
//! positive Z-axis intensity.
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful};

/// Portrait framebuffer width in pixels (exact 3:4 aspect ratio with [`HEIGHT`]).
pub const WIDTH: usize = 480;

/// Portrait framebuffer height in pixels (exact 3:4 aspect ratio with [`WIDTH`]).
pub const HEIGHT: usize = 640;

/// Half-span of the CRT deflection window in integrator units (`velocity * E-cycles`).
///
/// A standard full-scale Vectrex deflection (`velocity = ±127`, `scale = 127`) integrates
/// `~16,129..17,000` units from center, so `±18,000` frames the active display cleanly with a
/// small overscan margin.
pub const MAX_COORD: i32 = 18_000;

/// Per-frame phosphor persistence decay factor (`factor / 256`, ~40% retention at 50 Hz).
///
/// Smooths 25 Hz / 30 Hz vector lists without muddy ghosting.
const PERSISTENCE_NUM: u16 = 104;

/// A single beam emission recorded during a frame in integrator coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VectorSegment {
    /// Start X in integrator coordinates (`0` = screen center, `+` = right).
    pub x0: i32,
    /// Start Y in integrator coordinates (`0` = screen center, `+` = up).
    pub y0: i32,
    /// End X in integrator coordinates.
    pub x1: i32,
    /// End Y in integrator coordinates.
    pub y1: i32,
    /// Beam brightness (`1..=127`).
    pub intensity: u8,
}

/// P4 monochrome white-phosphor RGBA lookup table indexed by `0..=255` pixel intensity.
const P4_LUT: [[u8; 4]; 256] = {
    let mut lut = [[0u8; 4]; 256];
    let mut i = 0usize;
    while i < 256 {
        // Subtle cool blue-white P4 CRT phosphor tint: full bright = (242, 248, 255).
        let v = i as u32;
        let r = ((v * 242) / 255) as u8;
        let g = ((v * 248) / 255) as u8;
        let b = v as u8;
        lut[i] = [r, g, b, 0xFF];
        i += 1;
    }
    lut
};

/// Gamma-lifted brightness curve mapping Vectrex Z-axis DAC (`0..=127`) to `0..=255`.
const Z_TO_BRIGHTNESS: [u8; 128] = {
    let mut lut = [0u8; 128];
    let mut z = 1usize;
    while z < 128 {
        // Mild boost for low Z values ($20..$40) so dim stars/HUD lines stay visible like a CRT.
        let v = 32 + (z * 223) / 127;
        lut[z] = if v > 255 { 255 } else { v as u8 };
        z += 1;
    }
    lut
};

/// Analog CRT beam controls sampled from the 6522 VIA for a constant-state interval.
#[derive(Clone, Copy, Debug)]
pub struct BeamControl {
    /// True while VIA `CA2` (`~ZERO`) is low (integrators shorted to screen center).
    pub zero_active: bool,
    /// True while VIA `PB7` (`~RAMP`) is low (integrators deflecting).
    pub ramp_active: bool,
    /// True while VIA `CB2` (`~BLANK`) is high (electron beam enabled).
    pub unblanked: bool,
    /// Signed X velocity (`-128..=+127` plus offset trim).
    pub dx: i32,
    /// Signed Y velocity (`-128..=+127` plus offset trim).
    pub dy: i32,
    /// Signed Z-axis DAC (`1..=127` visible; `<= 0` dark).
    pub z: i8,
}

/// Analog X/Y integrator state and rasterized portrait framebuffer.
#[derive(Clone, Debug)]
pub struct VectorDisplay {
    /// Current X integrator position (`0` = center, `+` = right).
    pub x: i32,
    /// Current Y integrator position (`0` = center, `+` = up).
    pub y: i32,
    /// Beam segments emitted during the current frame.
    segments: Vec<VectorSegment>,
    /// Persistent monochrome phosphor intensity buffer (`WIDTH * HEIGHT`, `0..=255`).
    intensity: Vec<u8>,
    /// Sparse list of pixel indices where `intensity[idx] > 0` (no duplicates), avoiding full-screen
    /// scans across >97% black CRT pixels on every frame.
    lit_pixels: Vec<u32>,
    /// Rendered RGBA8888 framebuffer (`WIDTH * HEIGHT * 4`).
    framebuffer: Vec<u8>,
}

impl Default for VectorDisplay {
    fn default() -> Self {
        Self::new()
    }
}

impl VectorDisplay {
    /// Create a freshly zeroed vector display.
    #[must_use]
    pub fn new() -> Self {
        let mut framebuffer = vec![0u8; WIDTH * HEIGHT * 4];
        for px in framebuffer.as_chunks_mut::<4>().0 {
            px[3] = 0xFF;
        }
        Self {
            x: 0,
            y: 0,
            segments: Vec::with_capacity(1024),
            intensity: vec![0u8; WIDTH * HEIGHT],
            lit_pixels: Vec::with_capacity(16_384),
            framebuffer,
        }
    }

    /// Reset beam coordinates, phosphor buffer, and pending segments.
    pub fn reset(&mut self) {
        self.x = 0;
        self.y = 0;
        self.segments.clear();
        self.intensity.fill(0);
        self.lit_pixels.clear();
        for px in self.framebuffer.as_chunks_mut::<4>().0 {
            *px = [0, 0, 0, 0xFF];
        }
    }

    /// Clear per-frame segment list at the start of a new frame.
    pub fn begin_frame(&mut self) {
        self.segments.clear();
    }

    /// Pull the analog X/Y integrators back to screen center `(0, 0)` when `~ZERO` is active.
    #[inline]
    pub fn zero_integrators(&mut self) {
        self.x = 0;
        self.y = 0;
    }

    /// Advance the electron beam over `cycles` E-clock ticks with the given [`BeamControl`].
    #[inline]
    pub fn step_beam(&mut self, cycles: u32, ctrl: BeamControl) {
        if cycles == 0 {
            return;
        }
        if ctrl.zero_active {
            self.x = 0;
            self.y = 0;
            return;
        }

        let x0 = self.x;
        let y0 = self.y;
        if ctrl.ramp_active {
            let dt = cycles as i32;
            self.x = (self.x + ctrl.dx * dt).clamp(-MAX_COORD * 2, MAX_COORD * 2);
            self.y = (self.y + ctrl.dy * dt).clamp(-MAX_COORD * 2, MAX_COORD * 2);
        }

        if ctrl.unblanked && ctrl.z > 0 {
            let intensity = ctrl.z as u8;
            // Coalesce contiguous stationary points of identical brightness during long dot dwells.
            if x0 == self.x
                && y0 == self.y
                && let Some(last) = self.segments.last()
                && last.x0 == x0
                && last.y0 == y0
                && last.x1 == x0
                && last.y1 == y0
                && last.intensity >= intensity
            {
                return;
            }
            self.segments.push(VectorSegment { x0, y0, x1: self.x, y1: self.y, intensity });
        }
    }

    /// Segments emitted during the current/last frame.
    #[must_use]
    pub fn segments(&self) -> &[VectorSegment] {
        &self.segments
    }

    /// Monochrome P4 phosphor intensity buffer (`WIDTH * HEIGHT`, `0..=255`) for overlay extras.
    #[must_use]
    pub fn intensity_buffer(&self) -> &[u8] {
        &self.intensity
    }

    /// Rendered RGBA8888 framebuffer (`WIDTH * HEIGHT * 4`).
    #[must_use]
    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer
    }

    /// Decay persistence, rasterize all segments emitted this frame, and update the RGBA buffer.
    ///
    /// Maintains the exact same `intensity` and `framebuffer` bytes as a full-screen pass by
    /// tracking only non-zero pixels in `lit_pixels` (typically <3% of the 480×640 CRT) and
    /// deferring RGBA LUT conversion to a single pass once all segments have been accumulated.
    pub fn finish_frame(&mut self) {
        let fb = self.framebuffer.as_chunks_mut::<4>().0;
        let mut i = 0;
        while i < self.lit_pixels.len() {
            let idx = self.lit_pixels[i] as usize;
            let next = ((u16::from(self.intensity[idx]) * PERSISTENCE_NUM) >> 8) as u8;
            self.intensity[idx] = next;
            if next == 0 {
                fb[idx] = P4_LUT[0];
                self.lit_pixels.swap_remove(i);
            } else {
                i += 1;
            }
        }

        // Rasterize every emitted beam segment using deterministic fixed-point anti-aliasing.
        for i in 0..self.segments.len() {
            let seg = self.segments[i];
            let bright = Z_TO_BRIGHTNESS[usize::from(seg.intensity & 0x7F)];
            if bright == 0 {
                continue;
            }
            let (px0, py0) = to_screen_fp(seg.x0, seg.y0);
            let (px1, py1) = to_screen_fp(seg.x1, seg.y1);
            self.draw_segment_fp(px0, py0, px1, py1, bright);
        }

        // Convert final lit phosphor intensities to P4 RGBA once per pixel per frame.
        let fb = self.framebuffer.as_chunks_mut::<4>().0;
        let intensity = &self.intensity;
        for &idx in &self.lit_pixels {
            let idx = idx as usize;
            fb[idx] = P4_LUT[usize::from(intensity[idx])];
        }
    }

    /// Raise pixel `idx` to `val` if brighter, maintaining `lit_pixels` (RGBA is flushed once at
    /// the end of [`VectorDisplay::finish_frame`]).
    #[inline(always)]
    fn raise_intensity(intensity: &mut [u8], lit_pixels: &mut Vec<u32>, idx: usize, val: u8) {
        let prev = intensity[idx];
        if val > prev {
            if prev == 0 {
                lit_pixels.push(idx as u32);
            }
            intensity[idx] = val;
        }
    }

    /// Plot a soft 1-pixel core + faint bloom halo at integer screen coordinates `(x, y)`.
    #[inline]
    fn plot_glow(&mut self, x: i32, y: i32, bright: u8, halo: u8) {
        if x < 0 || x >= WIDTH as i32 || y < 0 || y >= HEIGHT as i32 {
            return;
        }
        let idx = (y as usize) * WIDTH + (x as usize);
        let intensity = &mut self.intensity[..WIDTH * HEIGHT];
        let lit = &mut self.lit_pixels;
        Self::raise_intensity(intensity, lit, idx, bright);
        if halo > 0 {
            if x > 0 {
                Self::raise_intensity(intensity, lit, idx - 1, halo);
            }
            if x + 1 < WIDTH as i32 {
                Self::raise_intensity(intensity, lit, idx + 1, halo);
            }
            if y > 0 {
                Self::raise_intensity(intensity, lit, idx - WIDTH, halo);
            }
            if y + 1 < HEIGHT as i32 {
                Self::raise_intensity(intensity, lit, idx + WIDTH, halo);
            }
        }
    }

    /// Rasterize a segment given in Q8 fixed-point screen coordinates (`1.0 px = 256`).
    fn draw_segment_fp(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, bright: u8) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let adx = dx.abs();
        let ady = dy.abs();
        // Subtle 4-neighbor phosphor bloom (~35% brightness) gives crisp anti-aliased CRT glow.
        let halo = ((u16::from(bright) * 90) >> 8) as u8;

        // Stationary dot or sub-pixel stroke.
        if adx < 128 && ady < 128 {
            self.plot_glow((x0 + 128) >> 8, (y0 + 128) >> 8, bright, halo);
            return;
        }

        // Step along the major axis at 1-pixel resolution with Q8 interpolation on minor axis.
        let steps = (adx.max(ady) + 255) >> 8;
        if steps <= 0 {
            self.plot_glow((x0 + 128) >> 8, (y0 + 128) >> 8, bright, halo);
            return;
        }
        let sx = dx / steps;
        let sy = dy / steps;
        let ix0 = (x0 + 128) >> 8;
        let iy0 = (y0 + 128) >> 8;
        let ix1 = (x0 + sx * steps + 128) >> 8;
        let iy1 = (y0 + sy * steps + 128) >> 8;

        // Fast interior path: when both endpoints stay strictly inside the 1-pixel border, every
        // interpolated pixel and its 4 bloom neighbors are guaranteed in bounds.
        if halo > 0
            && ix0 >= 1
            && ix0 < (WIDTH as i32 - 1)
            && ix1 >= 1
            && ix1 < (WIDTH as i32 - 1)
            && iy0 >= 1
            && iy0 < (HEIGHT as i32 - 1)
            && iy1 >= 1
            && iy1 < (HEIGHT as i32 - 1)
        {
            let intensity = &mut self.intensity[..WIDTH * HEIGHT];
            let lit = &mut self.lit_pixels;
            let mut cx = x0;
            let mut cy = y0;
            for _ in 0..=steps {
                let px = ((cx + 128) >> 8) as usize;
                let py = ((cy + 128) >> 8) as usize;
                let idx = py * WIDTH + px;
                Self::raise_intensity(intensity, lit, idx, bright);
                Self::raise_intensity(intensity, lit, idx - 1, halo);
                Self::raise_intensity(intensity, lit, idx + 1, halo);
                Self::raise_intensity(intensity, lit, idx - WIDTH, halo);
                Self::raise_intensity(intensity, lit, idx + WIDTH, halo);
                cx += sx;
                cy += sy;
            }
            return;
        }

        let mut cx = x0;
        let mut cy = y0;
        for _ in 0..=steps {
            self.plot_glow((cx + 128) >> 8, (cy + 128) >> 8, bright, halo);
            cx += sx;
            cy += sy;
        }
    }
}

/// Convert integrator `(x, y)` to Q8 fixed-point screen coordinates (`+X` right, `+Y` up).
#[inline]
fn to_screen_fp(x: i32, y: i32) -> (i32, i32) {
    let half_w = (WIDTH as i64) * 128; // (WIDTH / 2) * 256
    let half_h = (HEIGHT as i64) * 128; // (HEIGHT / 2) * 256
    let max_c = i64::from(MAX_COORD);
    let px = half_w + (i64::from(x) * half_w) / max_c;
    let py = half_h - (i64::from(y) * half_h) / max_c;
    (px as i32, py as i32)
}

impl Stateful for VectorDisplay {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"VECT", 1, |io, _| {
            self.x.state(io);
            self.y.state(io);
            let mut count = self.segments.len() as u32;
            count.state(io);
            if io.loading() {
                let capped = (count as usize).min(65_536);
                self.segments
                    .resize(capped, VectorSegment { x0: 0, y0: 0, x1: 0, y1: 0, intensity: 0 });
            }
            for seg in &mut self.segments {
                seg.x0.state(io);
                seg.y0.state(io);
                seg.x1.state(io);
                seg.y1.state(io);
                seg.intensity.state(io);
            }
            // Intensity buffer has fixed size `WIDTH * HEIGHT`.
            for p in &mut self.intensity {
                p.state(io);
            }
            if io.loading() {
                self.lit_pixels.clear();
                for (idx, (dst, &v)) in self
                    .framebuffer
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(self.intensity.iter())
                    .enumerate()
                {
                    *dst = P4_LUT[usize::from(v)];
                    if v != 0 {
                        self.lit_pixels.push(idx as u32);
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unblanked_ramp_draws_visible_pixels_and_zero_recenters_beam() {
        let mut disp = VectorDisplay::new();
        disp.begin_frame();
        // Deflect diagonally up-right for 100 cycles at velocity (100, 100) with Z=100
        disp.step_beam(
            100,
            BeamControl {
                zero_active: false,
                ramp_active: true,
                unblanked: true,
                dx: 100,
                dy: 100,
                z: 100,
            },
        );
        assert_eq!((disp.x, disp.y), (10_000, 10_000));
        assert_eq!(disp.segments().len(), 1);
        disp.finish_frame();

        let lit = disp.intensity_buffer().iter().filter(|&&v| v > 0).count();
        assert!(lit > 50, "expected lit pixels along diagonal vector, got {lit}");

        disp.zero_integrators();
        assert_eq!((disp.x, disp.y), (0, 0));
    }

    #[test]
    fn phosphor_persistence_decays_deterministically_across_blank_frames() {
        let mut disp = VectorDisplay::new();
        disp.begin_frame();
        disp.step_beam(
            10,
            BeamControl {
                zero_active: false,
                ramp_active: false,
                unblanked: true,
                dx: 0,
                dy: 0,
                z: 127,
            },
        );
        disp.finish_frame();
        let center = (HEIGHT / 2) * WIDTH + (WIDTH / 2);
        let peak = disp.intensity_buffer()[center];
        assert_eq!(peak, 255);

        disp.begin_frame();
        disp.finish_frame();
        let after1 = disp.intensity_buffer()[center];
        assert!(after1 > 0 && after1 < peak, "expected partial decay, got {after1}");
    }

    #[test]
    fn deferred_rgba_flush_matches_full_screen_lut_after_overlapping_and_clipped_segments() {
        let mut disp = VectorDisplay::new();
        // Frame 1: draw both an interior segment and a border-clipped segment.
        disp.begin_frame();
        disp.step_beam(
            80,
            BeamControl {
                zero_active: false,
                ramp_active: true,
                unblanked: true,
                dx: 100,
                dy: 80,
                z: 100,
            },
        );
        disp.step_beam(
            200,
            BeamControl {
                zero_active: false,
                ramp_active: true,
                unblanked: true,
                dx: 120,
                dy: 120,
                z: 127,
            },
        );
        disp.finish_frame();

        // Decay for several frames until some pixels reach zero and others stay lit.
        for _ in 0..8 {
            disp.begin_frame();
            disp.finish_frame();
            let fb = disp.framebuffer().as_chunks::<4>().0;
            for (idx, (&inten, &rgba)) in disp.intensity_buffer().iter().zip(fb.iter()).enumerate()
            {
                assert_eq!(rgba, P4_LUT[usize::from(inten)], "RGBA mismatch at pixel {idx}");
            }
        }
    }
}
