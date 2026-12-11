//! Translucent CRT screen overlays for vexemu (an optional extra crate).
//!
//! Real GCE Vectrex cartridges shipped with translucent colored plastic overlays that clipped in
//! front of the monochrome white-phosphor CRT. This extra decodes and composites player-supplied
//! overlay files placed in the `overlays/` folder of the app's data directory (`Values::Files`):
//! - `.svg` vector overlays (rasterized cleanly to any target resolution, including native GPU
//!   viewport dimensions),
//! - `.png` RGBA/RGB overlay images, and
//! - `.ovr` standard 540-wide little-endian ABGR4444 Vectrex overlay files.
//!
//! Choice `0` (`"None"`) is the default and leaves `vexemu-core`'s pure monochrome P4 output
//! untouched at zero runtime cost. Nothing in `crates/vexemu-core` depends on this crate; the app
//! enables it by default behind the `overlays` Cargo feature, and `forge-app` persists each
//! player's chosen overlay per game (`per_game: true`).
#![forbid(unsafe_code)]

use std::io::Cursor;

use resvg::{tiny_skia, usvg};

/// Folder name inside the app's data directory for player-supplied `.svg`, `.png`, and `.ovr` files.
pub const FOLDER: &str = "overlays";

/// Built-in choices before player files (`0` = `"None"`, pure monochrome P4 phosphor).
pub const NAMES: [&str; 1] = ["None"];

/// Pre-rasterized translucent plastic overlay matched to a target resolution.
#[derive(Clone, Debug)]
pub struct Overlay {
    width: usize,
    height: usize,
    /// Per-pixel straight (non-premultiplied) `[r, g, b, ambient_alpha]` (`0..=255`).
    ///
    /// `r, g, b` tint the glowing P4 white vector beam multiplicatively; `ambient_alpha` controls
    /// how faintly the colored plastic sheet and printed frame appear on unlit CRT glass.
    pixels: Vec<[u8; 4]>,
}

/// Returns `true` if `bytes` looks like an XML / SVG document.
#[must_use]
pub fn is_svg(bytes: &[u8]) -> bool {
    let trimmed =
        bytes.iter().position(|b| !b.is_ascii_whitespace()).map_or(&[][..], |i| &bytes[i..]);
    let head = &trimmed[..trimmed.len().min(512)];
    head.starts_with(b"<svg")
        || head.starts_with(b"<?xml")
        || head.starts_with(b"<!--")
        || head.windows(4).any(|w| w == b"<svg")
}

impl Overlay {
    /// Decode a player-supplied `.svg`, `.png`, or `.ovr` overlay file and rasterize/scale it to
    /// `width × height`.
    ///
    /// # Errors
    /// Returns an error message if the file format is unrecognized or malformed.
    pub fn from_file(bytes: &[u8], width: usize, height: usize) -> Result<Self, String> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Self::from_png(bytes, width, height)
        } else if is_svg(bytes) {
            Self::from_svg(bytes, width, height)
        } else {
            Self::from_ovr(bytes, width, height)
        }
    }

    /// Decode a player-supplied `.png` or `.ovr` overlay file at its native resolution without
    /// downscaling, or rasterize an `.svg` file at `fallback_w × fallback_h`.
    ///
    /// # Errors
    /// Returns an error message if the file format is unrecognized or malformed.
    pub fn from_file_native(
        bytes: &[u8],
        fallback_w: usize,
        fallback_h: usize,
    ) -> Result<Self, String> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Self::from_png_native(bytes)
        } else if is_svg(bytes) {
            Self::from_svg(bytes, fallback_w, fallback_h)
        } else {
            Self::from_ovr_native(bytes)
        }
    }

    /// Parse and rasterize an `.svg` vector overlay directly to `width × height`.
    ///
    /// # Errors
    /// Returns an error message if `bytes` is not valid SVG or target dimensions are out of range.
    pub fn from_svg(bytes: &[u8], width: usize, height: usize) -> Result<Self, String> {
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return Err(format!("overlay SVG target dimensions {width}x{height} out of range"));
        }
        let opts = usvg::Options::default();
        let tree =
            usvg::Tree::from_data(bytes, &opts).map_err(|e| format!("invalid SVG overlay: {e}"))?;
        let svg_size = tree.size();
        if svg_size.width() <= 0.0 || svg_size.height() <= 0.0 {
            return Err("SVG overlay has zero dimensions".into());
        }

        let mut pixmap = tiny_skia::Pixmap::new(width as u32, height as u32)
            .ok_or_else(|| format!("could not allocate {width}x{height} SVG pixmap"))?;
        let sx = (width as f32) / svg_size.width();
        let sy = (height as f32) / svg_size.height();
        let transform = tiny_skia::Transform::from_scale(sx, sy);
        resvg::render(&tree, transform, &mut pixmap.as_mut());

        // `tiny_skia::Pixmap` stores premultiplied RGBA; convert back to straight `[r, g, b, a]`
        // so ambient lighting and beam color tinting match `.png` and `.ovr` identically.
        let mut pixels = Vec::with_capacity(width * height);
        for px in pixmap.pixels() {
            let c = px.demultiply();
            pixels.push([c.red(), c.green(), c.blue(), c.alpha()]);
        }
        Ok(Self { width, height, pixels })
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

    /// Decode a standard Vectrex `.ovr` file at its native `540 × H` resolution.
    ///
    /// # Errors
    /// Returns an error message if `bytes` is empty, not a multiple of `540 * 2` bytes, or has an
    /// unreasonable height.
    pub fn from_ovr_native(bytes: &[u8]) -> Result<Self, String> {
        const OVR_WIDTH: usize = 540;
        const ROW_BYTES: usize = OVR_WIDTH * 2;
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
        Self::from_ovr(bytes, OVR_WIDTH, src_h)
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

    /// Decode a player-supplied `.png` file at its native dimensions.
    ///
    /// # Errors
    /// Returns an error message if the file is not a valid PNG or exceeds safe dimensions.
    pub fn from_png_native(bytes: &[u8]) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let reader = decoder.read_info().map_err(|e| format!("invalid PNG overlay: {e}"))?;
        let info = reader.info();
        let w = info.width as usize;
        let h = info.height as usize;
        Self::from_png(bytes, w, h)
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

    /// Raw straight RGBA8888 pixels (`width * height` entries) for GPU texture upload.
    #[must_use]
    pub fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    /// Return straight RGBA8888 pixels modulated by `opacity_percent` (`0..=100`).
    ///
    /// At `100`, returns an exact copy of [`Self::pixels`]. At lower percentages, scales the
    /// ambient plastic alpha down and blends the color filter tint toward neutral white so GPU
    /// overlay compositing matches CPU opacity modulation.
    #[must_use]
    pub fn pixels_with_opacity(&self, opacity_percent: u8) -> Vec<[u8; 4]> {
        let op = u16::from(opacity_percent.min(100));
        if op == 100 {
            return self.pixels.clone();
        }
        let inv = 100 - op;
        self.pixels
            .iter()
            .map(|&[r, g, b, a]| {
                if a == 0 {
                    return [r, g, b, 0];
                }
                let nr = ((u16::from(r) * op + 255 * inv) / 100) as u8;
                let ng = ((u16::from(g) * op + 255 * inv) / 100) as u8;
                let nb = ((u16::from(b) * op + 255 * inv) / 100) as u8;
                let na = ((u16::from(a) * op) / 100) as u8;
                [nr, ng, nb, na]
            })
            .collect()
    }

    /// Blend the monochrome P4 phosphor intensity buffer (`0..=255`) through this translucent
    /// plastic overlay into an RGBA8888 output slice at full (`100%`) opacity.
    pub fn apply(&self, intensity: &[u8], dst_rgba: &mut [u8]) {
        self.apply_with_opacity(intensity, dst_rgba, 100);
    }

    /// Blend the monochrome P4 phosphor intensity buffer (`0..=255`) through this translucent
    /// plastic overlay into an RGBA8888 output slice, modulating tint and ambient strength by
    /// `opacity_percent` (`0..=100`).
    pub fn apply_with_opacity(&self, intensity: &[u8], dst_rgba: &mut [u8], opacity_percent: u8) {
        let op = u16::from(opacity_percent.min(100));
        let inv = 100 - op;
        for ((dst, &beam), &[tr, tg, tb, ta]) in
            dst_rgba.as_chunks_mut::<4>().0.iter_mut().zip(intensity.iter()).zip(self.pixels.iter())
        {
            *dst = blend_overlay_pixel(beam, [tr, tg, tb, ta], op, inv);
        }
    }

    /// Blend an arbitrarily scaled monochrome intensity buffer (`dst_w` by `dst_h`) through this
    /// overlay with `opacity_percent` (`0..=100`), sampling nearest overlay texels.
    pub fn apply_scaled(
        &self,
        intensity: &[u8],
        dst_w: usize,
        dst_h: usize,
        dst_rgba: &mut [u8],
        opacity_percent: u8,
    ) {
        if dst_w == self.width && dst_h == self.height {
            self.apply_with_opacity(intensity, dst_rgba, opacity_percent);
            return;
        }
        if dst_w == 0 || dst_h == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let op = u16::from(opacity_percent.min(100));
        let inv = 100 - op;
        let out_px = dst_rgba.as_chunks_mut::<4>().0;
        let rows = dst_h.min(intensity.len() / dst_w).min(out_px.len() / dst_w);
        for y in 0..rows {
            let sy = (y * self.height) / dst_h;
            let ov_row = &self.pixels[sy * self.width..(sy + 1) * self.width];
            let inten_row = &intensity[y * dst_w..(y + 1) * dst_w];
            let dst_row = &mut out_px[y * dst_w..(y + 1) * dst_w];
            for x in 0..dst_w {
                let sx = (x * self.width) / dst_w;
                dst_row[x] = blend_overlay_pixel(inten_row[x], ov_row[sx], op, inv);
            }
        }
    }
}

#[inline(always)]
fn blend_overlay_pixel(beam: u8, [tr, tg, tb, ta]: [u8; 4], op: u16, inv: u16) -> [u8; 4] {
    let b = u16::from(beam);
    let a = if op == 100 { u16::from(ta) } else { (u16::from(ta) * op) / 100 };
    let hot = b.saturating_sub(210) >> 1;
    let amb_scale = (a * 115) >> 8;
    let amb_r = (u16::from(tr) * amb_scale) >> 8;
    let amb_g = (u16::from(tg) * amb_scale) >> 8;
    let amb_b = (u16::from(tb) * amb_scale) >> 8;

    let (base_r, base_g, base_b) = if ta == 0 {
        (255u16, 255u16, 255u16)
    } else if tr < 24 && tg < 24 && tb < 24 {
        let floor = if ta < 128 { 112u16 } else { 48u16 };
        (floor, floor, floor)
    } else {
        (u16::from(tr), u16::from(tg), u16::from(tb))
    };

    let (tint_r, tint_g, tint_b) = if op == 100 {
        (base_r, base_g, base_b)
    } else {
        (
            (base_r * op + 242 * inv) / 100,
            (base_g * op + 248 * inv) / 100,
            (base_b * op + 255 * inv) / 100,
        )
    };

    let r = (amb_r + ((b * tint_r) >> 8) + hot).min(255) as u8;
    let g = (amb_g + ((b * tint_g) >> 8) + hot).min(255) as u8;
    let bl = (amb_b + ((b * tint_b) >> 8) + hot).min(255) as u8;
    [r, g, bl, 0xFF]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_overlay_rasterizes_to_arbitrary_dimensions_and_tints_vectors() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <rect x="0" y="0" width="100" height="100" fill="#00ff00" fill-opacity="0.5"/>
        </svg>"##;
        assert!(is_svg(svg));
        let ov = Overlay::from_file(svg, 32, 48).unwrap();
        assert_eq!((ov.width(), ov.height()), (32, 48));
        let intensity = vec![200u8; 32 * 48];
        let mut out = vec![0u8; 32 * 48 * 4];
        ov.apply(&intensity, &mut out);
        assert!(out[1] > 180 && out[0] < 20 && out[2] < 20 && out[3] == 0xFF);
    }

    #[test]
    fn png_overlay_decodes_scales_and_tints_vectors() {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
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
    fn invalid_overlay_returns_error() {
        assert!(Overlay::from_png(b"not a png", 360, 480).is_err());
        assert!(Overlay::from_svg(b"<svg><broken", 360, 480).is_err());
        assert!(Overlay::from_file(b"not valid", 360, 480).is_err());
    }

    #[test]
    fn opacity_modulation_scales_ambient_and_tint_cleanly() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">
            <rect x="0" y="0" width="10" height="10" fill="#00ff00" fill-opacity="0.8"/>
        </svg>"##;
        let ov = Overlay::from_svg(svg, 4, 4).unwrap();
        let inten = vec![200u8; 16];
        let mut full = vec![0u8; 64];
        let mut half = vec![0u8; 64];
        ov.apply_with_opacity(&inten, &mut full, 100);
        ov.apply_with_opacity(&inten, &mut half, 50);
        // At 50% opacity, red/blue bleed back toward neutral P4 white compared to 100% pure green.
        assert!(half[0] > full[0], "expected warmer neutral blend at 50%: {half:?} vs {full:?}");
        assert!(half[2] > full[2]);

        let scaled_px = ov.pixels_with_opacity(50);
        assert!(scaled_px[0][3] < ov.pixels()[0][3]);
        assert_eq!(ov.pixels_with_opacity(100), ov.pixels());
    }
}
