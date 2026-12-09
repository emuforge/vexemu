//! Translucent CRT screen overlays for vexemu (an optional extra crate).
//!
//! Real GCE Vectrex cartridges shipped with translucent colored plastic overlays that clipped in
//! front of the monochrome white-phosphor CRT. This extra applies either:
//! - built-in original geometric color-filter overlays (choice `1..`), or
//! - player-supplied `.ovr` (standard 540-wide little-endian ABGR4444 Vectrex overlay files) or
//!   `.png` overlay images placed in the `overlays/` folder of the app's data directory
//!   (`Values::Files`).
//!
//! Choice `0` (`"None"`) is the default and leaves `vexemu-core`'s pure monochrome P4 output
//! untouched at zero runtime cost. Nothing in `crates/vexemu-core` depends on this crate; the app
//! enables it by default behind the `overlays` Cargo feature.
#![forbid(unsafe_code)]

use std::io::Cursor;

/// Folder name inside the app's data directory for player-supplied `.png` overlays.
pub const FOLDER: &str = "overlays";

/// Built-in overlay choices by name (`0` = `"None"`, pure monochrome P4 phosphor).
pub const NAMES: [&str; 8] =
    ["None", "Blue CRT", "Amber", "Green", "Space", "Arcade", "Starfield", "Arena"];

/// Pre-rasterized translucent plastic overlay matched to the framebuffer dimensions.
#[derive(Clone, Debug)]
pub struct Overlay {
    width: usize,
    height: usize,
    /// Per-pixel `[r, g, b, ambient_alpha]` (`0..=255`).
    ///
    /// `r, g, b` tint the glowing P4 white vector beam multiplicatively; `ambient_alpha` controls
    /// how faintly the colored plastic sheet and frame lines appear on unlit CRT glass.
    pixels: Vec<[u8; 4]>,
}

impl Overlay {
    /// Build one of the built-in original overlays (`choice` in `1..NAMES.len()`).
    /// Returns `None` for choice `0` (`"None"`) or out-of-range indices.
    #[must_use]
    pub fn builtin(choice: usize, width: usize, height: usize) -> Option<Self> {
        if choice == 0 || choice >= NAMES.len() || width == 0 || height == 0 {
            return None;
        }
        let mut pixels = vec![[255u8, 255, 255, 0]; width * height];
        for y in 0..height {
            let yn = (y * 1000) / height; // 0..999 top-to-bottom
            for x in 0..width {
                let xn = (x * 1000) / width; // 0..999 left-to-right
                let border = x < 6 || x + 6 >= width || y < 6 || y + 6 >= height;
                let px = match choice {
                    // 1: Blue CRT — subtle curved cobalt-blue CRT glass tint
                    1 => {
                        let dx = (xn as i32 - 500).abs();
                        let dy = (yn as i32 - 500).abs();
                        let edge = dx > 465 || dy > 470;
                        if edge { [90, 165, 255, 160] } else { [155, 210, 255, 70] }
                    }
                    // 2: Amber — warm monochrome amber CRT tint
                    2 => [255, 185, 65, 45],
                    // 3: Green — classic P1 green vector CRT tint
                    3 => [95, 255, 130, 45],
                    // 4: Space — crimson HUD bar, deep cobalt space field, cyan lower deck
                    4 => {
                        if border {
                            [95, 180, 255, 210]
                        } else if yn < 140 {
                            [255, 95, 95, 125]
                        } else if yn > 860 {
                            [80, 225, 255, 125]
                        } else {
                            [115, 185, 255, 85]
                        }
                    }
                    // 5: Arcade — yellow top score band, emerald center playfield, cyan bottom
                    5 => {
                        if border {
                            [255, 220, 85, 210]
                        } else if yn < 150 {
                            [255, 225, 85, 120]
                        } else if yn > 840 {
                            [85, 225, 255, 120]
                        } else {
                            [95, 245, 145, 95]
                        }
                    }
                    // 6: Starfield — indigo upper field, subtle gold reticle, azure lower cockpit
                    6 => {
                        let cross = ((xn as i32 - 500).abs() < 4 && (yn as i32 - 500).abs() < 45)
                            || ((yn as i32 - 500).abs() < 4 && (xn as i32 - 500).abs() < 60);
                        if border {
                            [130, 155, 255, 210]
                        } else if cross {
                            [255, 215, 90, 220]
                        } else if yn < 140 {
                            [180, 135, 255, 115]
                        } else if yn > 850 {
                            [90, 200, 255, 120]
                        } else {
                            [135, 175, 255, 80]
                        }
                    }
                    // 7: Arena — ruby top zone, bright amber center court, teal bottom zone
                    7 => {
                        let mid_line = (yn as i32 - 500).abs() < 3 && xn > 50 && xn < 950;
                        if border || mid_line {
                            [255, 160, 75, 210]
                        } else if yn < 160 {
                            [255, 100, 115, 120]
                        } else if yn > 840 {
                            [80, 230, 205, 120]
                        } else {
                            [255, 200, 105, 95]
                        }
                    }
                    _ => [255, 255, 255, 0],
                };
                pixels[y * width + x] = px;
            }
        }
        Some(Self { width, height, pixels })
    }

    /// Decode a player-supplied `.ovr` or `.png` overlay file and scale it to `width × height`.
    ///
    /// Automatically detects PNG files by magic header (`\x89PNG`) and treats raw 16-bit
    /// 540-pixel-wide files (multiples of 1,080 bytes) as standard Vectrex `.ovr` overlays.
    ///
    /// # Errors
    /// Returns an error message if the file format is unrecognized or malformed.
    pub fn from_file(bytes: &[u8], width: usize, height: usize) -> Result<Self, String> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Self::from_png(bytes, width, height)
        } else {
            Self::from_ovr(bytes, width, height)
        }
    }

    /// Decode a standard Vectrex `.ovr` file (raw 540-pixel-wide little-endian `ABGR4444`:
    /// nibble 0 = R, nibble 1 = G, nibble 2 = B, nibble 3 = A) and scale to `width × height`.
    ///
    /// # Errors
    /// Returns an error message if `bytes` is empty, not a multiple of `540 * 2` bytes, or has an
    /// unreasonable height.
    pub fn from_ovr(bytes: &[u8], width: usize, height: usize) -> Result<Self, String> {
        const OVR_WIDTH: usize = 540;
        const ROW_BYTES: usize = OVR_WIDTH * 2;
        if width == 0 || height == 0 {
            return Err("overlay target dimensions must be non-zero".into());
        }
        if bytes.is_empty() || !bytes.len().is_multiple_of(ROW_BYTES) {
            return Err(format!(
                "invalid .ovr overlay size {} bytes (expected a non-zero multiple of {ROW_BYTES})",
                bytes.len()
            ));
        }
        let src_h = bytes.len() / ROW_BYTES;
        if !(64..=2048).contains(&src_h) {
            return Err(format!(".ovr height {src_h} out of supported range"));
        }

        let mut pixels = vec![[255u8, 255, 255, 0]; width * height];
        for y in 0..height {
            let sy = (y * src_h) / height;
            let row_off = sy * ROW_BYTES;
            for x in 0..width {
                let sx = (x * OVR_WIDTH) / width;
                let off = row_off + sx * 2;
                let lo = bytes[off];
                let hi = bytes[off + 1];
                let r = (lo & 0x0F) * 17;
                let g = (lo >> 4) * 17;
                let b = (hi & 0x0F) * 17;
                let a = (hi >> 4) * 17;
                pixels[y * width + x] = [r, g, b, a];
            }
        }
        Ok(Self { width, height, pixels })
    }

    /// Decode a player-supplied `.png` file and scale it to `width × height`.
    ///
    /// # Errors
    /// Returns an error message if the file is not a valid PNG or exceeds safe dimensions.
    pub fn from_png(bytes: &[u8], width: usize, height: usize) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("overlay target dimensions must be non-zero".into());
        }
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| format!("invalid PNG overlay: {e}"))?;
        let info = reader.info();
        if info.width == 0 || info.height == 0 || info.width > 4096 || info.height > 4096 {
            return Err(format!(
                "overlay PNG dimensions {}x{} out of range",
                info.width, info.height
            ));
        }
        let src_w = info.width as usize;
        let src_h = info.height as usize;
        let buf_len = reader.output_buffer_size().ok_or("PNG buffer size overflow")?;
        let mut buf = vec![0u8; buf_len];
        let frame = reader.next_frame(&mut buf).map_err(|e| format!("PNG decode failed: {e}"))?;
        let raw = &buf[..frame.buffer_size()];
        let color = frame.color_type;

        let sample_rgba = |sx: usize, sy: usize| -> [u8; 4] {
            match color {
                png::ColorType::Rgba => {
                    let i = (sy * src_w + sx) * 4;
                    [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]
                }
                png::ColorType::Rgb => {
                    let i = (sy * src_w + sx) * 3;
                    [raw[i], raw[i + 1], raw[i + 2], 180]
                }
                png::ColorType::GrayscaleAlpha => {
                    let i = (sy * src_w + sx) * 2;
                    [raw[i], raw[i], raw[i], raw[i + 1]]
                }
                png::ColorType::Grayscale => {
                    let v = raw[sy * src_w + sx];
                    [v, v, v, 180]
                }
                png::ColorType::Indexed => [255, 255, 255, 0],
            }
        };

        let mut pixels = vec![[255u8, 255, 255, 0]; width * height];
        for y in 0..height {
            let sy = (y * src_h) / height;
            for x in 0..width {
                let sx = (x * src_w) / width;
                pixels[y * width + x] = sample_rgba(sx, sy);
            }
        }
        Ok(Self { width, height, pixels })
    }

    /// Overlay width in pixels.
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Overlay height in pixels.
    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// Blend the monochrome P4 phosphor intensity buffer (`0..=255`) through this translucent
    /// plastic overlay into an RGBA8888 output slice.
    ///
    /// Models a real printed translucent acetate sheet placed in front of a monochrome CRT:
    /// - Under room light, the tinted sheet and printed artwork/borders are visible even on dark
    ///   glass (`ambient = color * alpha * ~0.45`, so opaque ink/borders stand out clearly while
    ///   clear tinted film remains a subtle dark sheen).
    /// - Where the white P4 electron beam glows behind the sheet, it illuminates the overlay's
    ///   color at full brightness with a slight white-hot phosphor bloom at peak intensity.
    pub fn apply(&self, intensity: &[u8], dst_rgba: &mut [u8]) {
        for ((dst, &beam), &[tr, tg, tb, ta]) in
            dst_rgba.as_chunks_mut::<4>().0.iter_mut().zip(intensity.iter()).zip(self.pixels.iter())
        {
            let b = u16::from(beam);
            let a = u16::from(ta);
            let hot = b.saturating_sub(210) >> 1;
            // Scale ambient by ~0.45 at alpha=255 (`* 115 >> 16`) so printed artwork, borders, and
            // colored zones are clearly visible on unlit glass without washing out glowing vectors.
            let amb_scale = (a * 115) >> 8;
            let amb_r = (u16::from(tr) * amb_scale) >> 8;
            let amb_g = (u16::from(tg) * amb_scale) >> 8;
            let amb_b = (u16::from(tb) * amb_scale) >> 8;

            // Vectors shine brightly through the colored plastic; if an overlay pixel is pure black
            // printed ink (`r, g, b` all near 0), keep a faint bleed-through so the beam stays visible.
            let is_black_ink = tr < 24 && tg < 24 && tb < 24;
            let (tint_r, tint_g, tint_b) = if is_black_ink {
                (48u16, 48u16, 48u16)
            } else {
                (u16::from(tr), u16::from(tg), u16::from(tb))
            };

            let r = (amb_r + ((b * tint_r) >> 8) + hot).min(255) as u8;
            let g = (amb_g + ((b * tint_g) >> 8) + hot).min(255) as u8;
            let bl = (amb_b + ((b * tint_b) >> 8) + hot).min(255) as u8;
            *dst = [r, g, bl, 0xFF];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_zero_is_none_and_all_builtin_overlays_render_cleanly() {
        assert!(Overlay::builtin(0, 480, 640).is_none());
        for idx in 1..NAMES.len() {
            let ov = Overlay::builtin(idx, 480, 640).expect("built-in overlay");
            let mut intensity = vec![0u8; 480 * 640];
            intensity[320 * 480 + 240] = 255;
            let mut rgba = vec![0u8; 480 * 640 * 4];
            ov.apply(&intensity, &mut rgba);
            let center = &rgba[(320 * 480 + 240) * 4..(320 * 480 + 240) * 4 + 4];
            assert_eq!(center[3], 0xFF);
            assert!(center[0] > 0 || center[1] > 0 || center[2] > 0);
        }
    }

    #[test]
    fn png_overlay_decodes_scales_and_tints_vectors() {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            // Solid green translucent sheet
            writer
                .write_image_data(&[0, 255, 0, 200, 0, 255, 0, 200, 0, 255, 0, 200, 0, 255, 0, 200])
                .unwrap();
        }
        let ov = Overlay::from_png(&png_bytes, 8, 8).unwrap();
        let intensity = vec![200u8; 64];
        let mut out = vec![0u8; 64 * 4];
        ov.apply(&intensity, &mut out);
        assert!(out[1] > 180 && out[0] < 20 && out[2] < 20 && out[3] == 0xFF);
    }

    #[test]
    fn ovr_abgr4444_overlay_decodes_scales_and_tints_vectors() {
        // Build a synthetic 540x720 .ovr filled with translucent yellow (R=15, G=15, B=0, A=3 -> [0xFF, 0x30])
        let mut ovr = vec![0u8; 540 * 720 * 2];
        for px in ovr.as_chunks_mut::<2>().0 {
            *px = [0xFF, 0x30];
        }
        let ov = Overlay::from_file(&ovr, 16, 16).unwrap();
        let intensity = vec![200u8; 256];
        let mut out = vec![0u8; 256 * 4];
        ov.apply(&intensity, &mut out);
        assert!(out[0] > 180 && out[1] > 180 && out[2] < 20 && out[3] == 0xFF);
    }

    #[test]
    fn invalid_png_overlay_returns_error() {
        assert!(Overlay::from_png(b"not a png", 360, 480).is_err());
        assert!(Overlay::from_file(b"not valid", 360, 480).is_err());
    }
}
