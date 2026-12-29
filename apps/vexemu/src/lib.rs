//! vexemu's standalone mode. The app shell is forge's: this defines the GCE Vectrex's controls,
//! settings, file formats, and joins `vexemu-core` (plus optional extras `vexemu-overlays`,
//! `vexemu-gpu-vectors`, and `vector_tuning`) to `forge-app`.
//!
//! Exposed as a library so Android, libretro, WebAssembly, and multi-core front ends all reuse
//! the exact same [`CORE`] and [`EMULATOR`].
#![deny(unsafe_code)]

use forge_app::screen::Screen;
#[cfg(all(feature = "gpu-vectors", unix))]
use forge_app::screen::{
    DRM_FORMAT_ABGR8888, DRM_FORMAT_MOD_LINEAR, DmabufPicture, SharedBuffer, SharedPicture,
};
#[cfg(feature = "overlays")]
use forge_app::standalone::Files;
use forge_app::standalone::{
    Axis, Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start, Values,
};
#[cfg(feature = "vector_tuning")]
use forge_extra_phosphor::{PhosphorFilter, PhosphorMode};
use vexemu_core::input::button;
use vexemu_core::vector::MAX_COORD;
#[cfg(feature = "vector_tuning")]
use vexemu_core::vector::VectorSegment;
use vexemu_core::{
    AUDIO_RATE, Console as Vectrex, Controller, FRAME_RATE, HEIGHT, Input as Held, Settings, WIDTH,
};

/// FourCC format tag for resolution-independent CRT vector command packets consumed by host GPU
/// renderers (WebGPU / WebGL2 via `forge-wasm` / `emuforge-gpu.mjs`).
const VEC1_FORMAT: [u8; 4] = *b"VEC1";
const VEC1_VERSION: u32 = 1;
const VEC1_FLAG_CLEAR_PERSISTENCE: u32 = 1 << 0;
const VEC1_HEADER_BYTES: usize = 48;
const VEC1_SEGMENT_BYTES: usize = 32;
const VEC1_DEFAULT_PERSISTENCE: f32 = 0.42;
const VEC1_DEFAULT_LINE_RADIUS: f32 = 0.70;
const VEC1_PHOSPHOR_P4: [f32; 3] = [0.949, 0.973, 1.0];

const fn btn(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// Vectrex hand controller buttons mapped to the standard emuforge gamepad layout.
///
/// The Vectrex controller has an analog joystick plus four pushbuttons (`1`-`4`, left to right).
/// `start` aliases Button 4 so pressing Enter or Gamepad Start naturally starts games.
static BUTTONS: [Button; 9] = [
    btn("up", "up"),
    btn("down", "down"),
    btn("left", "left"),
    btn("right", "right"),
    btn("button_1", "west"),
    btn("button_2", "north"),
    btn("button_3", "south"),
    btn("button_4", "east"),
    btn("start", "start"),
];

/// Analog left joystick axes mapped directly to the Vectrex controller's X/Y potentiometers.
static AXES: [Axis; 2] = [
    Axis { names: ["stick_left", "stick_right"], pad: "left_x", keys: i16::MAX },
    Axis { names: ["stick_down", "stick_up"], pad: "left_y", keys: i16::MAX },
];

const HAS_OVERLAYS: usize = if cfg!(feature = "overlays") { 1 } else { 0 };
const HAS_GPU_VECTORS: usize = if cfg!(feature = "gpu-vectors") { 1 } else { 0 };
const HAS_VECTOR_TUNING: usize = if cfg!(feature = "vector_tuning") { 1 } else { 0 };

#[cfg(feature = "overlays")]
const OVERLAY: usize = 0;
#[cfg(feature = "overlays")]
const OVERLAY_OPACITY: usize = 1;
const STICK_MODE: usize = HAS_OVERLAYS * 2;
#[cfg(feature = "gpu-vectors")]
const GPU_VECTORS: usize = STICK_MODE + 1;
#[cfg(feature = "vector_tuning")]
const PHOSPHOR: usize = STICK_MODE + 1 + HAS_GPU_VECTORS;
#[cfg(feature = "vector_tuning")]
const LINE_BRIGHTNESS: usize = PHOSPHOR + 1;
#[cfg(feature = "vector_tuning")]
const BLOOM_BRIGHTNESS: usize = PHOSPHOR + 2;
#[cfg(feature = "vector_tuning")]
const SW_RENDER_SCALE: usize = PHOSPHOR + 3;

const SETTING_COUNT: usize = 1 + HAS_OVERLAYS * 2 + HAS_GPU_VECTORS + HAS_VECTOR_TUNING * 4;

const fn setting(
    name: &'static str,
    label: &'static str,
    values: Values,
    default: i32,
    per_game: bool,
) -> Setting {
    Setting {
        name,
        label,
        values,
        default,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game,
    }
}

const fn build_settings() -> [Setting; SETTING_COUNT] {
    let placeholder = setting("", "", Values::Toggle, 0, false);
    let mut out = [placeholder; SETTING_COUNT];
    let mut i = 0;

    #[cfg(feature = "overlays")]
    {
        out[i] = setting(
            "overlay",
            "Overlay",
            Values::Files(Files::new(&vexemu_overlays::NAMES, vexemu_overlays::FOLDER)),
            0,
            true,
        );
        i += 1;
        out[i] = setting(
            "overlay_opacity",
            "Overlay opacity",
            Values::Range(25, 100, 25, "%"),
            100,
            true,
        );
        i += 1;
    }

    out[i] =
        setting("stick_mode", "Joystick mode", Values::Choice(&["Analog", "Digital"]), 0, false);
    i += 1;

    #[cfg(feature = "gpu-vectors")]
    {
        out[i] = setting("gpu_vectors", "GPU vectors", Values::Toggle, 0, false);
        i += 1;
    }

    #[cfg(feature = "vector_tuning")]
    {
        out[i] = setting(
            "phosphor",
            "Phosphor persistence",
            Values::Choice(PhosphorMode::CHOICES),
            0,
            false,
        );
        i += 1;
        out[i] = setting(
            "line_brightness",
            "Line brightness",
            Values::Choice(&["1", "2", "3", "4", "5 (Default)", "6", "7", "8", "9"]),
            4,
            false,
        );
        i += 1;
        out[i] = setting(
            "bloom_brightness",
            "Bloom glow",
            Values::Choice(&["Off", "Low", "Medium", "High"]),
            0,
            false,
        );
        i += 1;
        out[i] = setting(
            "sw_render_scale",
            "Software render scale",
            Values::Choice(&["1x", "2x", "3x"]),
            0,
            false,
        );
        i += 1;
    }

    let _ = i;
    out
}

/// Flat ordered settings list (most-used player settings first).
static SETTINGS: [Setting; SETTING_COUNT] = build_settings();

/// What `forge-app` runs.
pub static EMULATOR: Emulator = Emulator {
    name: "vexemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["vec", "bin", "rom"],
    buttons: &BUTTONS,
    own_screen: true,
    settings: &SETTINGS,
    help:
        "\
Joystick: left analog stick, D-pad, or arrow keys / W A S D
Buttons 1-4: west (1), north (2), south (3), east or Start/Enter (4)
GPU vectors: toggle native-resolution Vulkan vector rendering in Settings
Overlays: place .svg, .png, or .ovr files in overlays/ and pick one per game in Settings -> Overlay",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

#[cfg(feature = "gpu-vectors")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum GpuSharing {
    Unknown,
    On,
    Off,
}

#[cfg(feature = "vector_tuning")]
/// P4 cool blue-white phosphor RGBA lookup table matching `vexemu-core`.
const P4_LUT: [[u8; 4]; 256] = {
    let mut lut = [[0u8; 4]; 256];
    let mut i = 0usize;
    while i < 256 {
        let v = i as u32;
        lut[i] = [((v * 242) / 255) as u8, ((v * 248) / 255) as u8, v as u8, 0xFF];
        i += 1;
    }
    lut
};

/// Gamma-lifted brightness curve mapping Vectrex Z-axis DAC (`0..=127`) to `0..=255`.
const Z_TO_BRIGHTNESS: [u8; 128] = {
    let mut lut = [0u8; 128];
    let mut z = 1usize;
    while z < 128 {
        let v = 32 + (z * 223) / 127;
        lut[z] = if v > 255 { 255 } else { v as u8 };
        z += 1;
    }
    lut
};

#[cfg(feature = "vector_tuning")]
/// Integer-upscaled CPU vector rasterizer for Libretro / WASM / standalone software rendering.
///
/// Allocates zero bytes while `scale <= 1`.
#[derive(Default)]
struct ScaledRasterizer {
    scale: usize,
    width: usize,
    height: usize,
    intensity: Vec<u8>,
    lit_pixels: Vec<u32>,
}

#[cfg(feature = "vector_tuning")]
impl ScaledRasterizer {
    fn reset(&mut self) {
        self.intensity.fill(0);
        self.lit_pixels.clear();
    }

    fn clear_buffers(&mut self) {
        self.scale = 0;
        self.width = 0;
        self.height = 0;
        self.intensity.clear();
        self.intensity.shrink_to_fit();
        self.lit_pixels.clear();
        self.lit_pixels.shrink_to_fit();
    }

    fn ensure_scale(&mut self, scale: usize) {
        if scale <= 1 {
            if self.scale > 1 {
                self.clear_buffers();
            }
            return;
        }
        if self.scale != scale {
            self.scale = scale;
            self.width = WIDTH * scale;
            self.height = HEIGHT * scale;
            self.intensity.clear();
            self.intensity.resize(self.width * self.height, 0);
            self.lit_pixels.clear();
        }
    }

    fn rasterize_frame(&mut self, segments: &[VectorSegment], scale: usize) {
        self.ensure_scale(scale);
        if scale <= 1 {
            return;
        }
        // Decay previous frame persistence identically to `vexemu-core` (104 / 256).
        let mut i = 0;
        while i < self.lit_pixels.len() {
            let idx = self.lit_pixels[i] as usize;
            let next = ((u16::from(self.intensity[idx]) * 104) >> 8) as u8;
            self.intensity[idx] = next;
            if next == 0 {
                self.lit_pixels.swap_remove(i);
            } else {
                i += 1;
            }
        }

        let w = self.width;
        let h = self.height;
        let half_w = (w as i64) * 128;
        let half_h = (h as i64) * 128;
        let max_c = i64::from(MAX_COORD);

        for seg in segments {
            let bright = Z_TO_BRIGHTNESS[usize::from(seg.intensity & 0x7F)];
            if bright == 0 {
                continue;
            }
            let x0 = (half_w + (i64::from(seg.x0) * half_w) / max_c) as i32;
            let y0 = (half_h - (i64::from(seg.y0) * half_h) / max_c) as i32;
            let x1 = (half_w + (i64::from(seg.x1) * half_w) / max_c) as i32;
            let y1 = (half_h - (i64::from(seg.y1) * half_h) / max_c) as i32;
            self.draw_segment_fp(x0, y0, x1, y1, bright);
        }
    }

    #[inline(always)]
    fn raise(intensity: &mut [u8], lit: &mut Vec<u32>, idx: usize, val: u8) {
        let prev = intensity[idx];
        if val > prev {
            if prev == 0 {
                lit.push(idx as u32);
            }
            intensity[idx] = val;
        }
    }

    #[inline]
    fn plot_glow(&mut self, x: i32, y: i32, bright: u8, halo: u8) {
        let w = self.width as i32;
        let h = self.height as i32;
        if x < 0 || x >= w || y < 0 || y >= h {
            return;
        }
        let wu = self.width;
        let idx = (y as usize) * wu + (x as usize);
        Self::raise(&mut self.intensity, &mut self.lit_pixels, idx, bright);
        if halo > 0 {
            if x > 0 {
                Self::raise(&mut self.intensity, &mut self.lit_pixels, idx - 1, halo);
            }
            if x + 1 < w {
                Self::raise(&mut self.intensity, &mut self.lit_pixels, idx + 1, halo);
            }
            if y > 0 {
                Self::raise(&mut self.intensity, &mut self.lit_pixels, idx - wu, halo);
            }
            if y + 1 < h {
                Self::raise(&mut self.intensity, &mut self.lit_pixels, idx + wu, halo);
            }
        }
    }

    fn draw_segment_fp(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, bright: u8) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let adx = dx.abs();
        let ady = dy.abs();
        let halo = ((u16::from(bright) * 90) >> 8) as u8;
        if adx < 128 && ady < 128 {
            self.plot_glow((x0 + 128) >> 8, (y0 + 128) >> 8, bright, halo);
            return;
        }
        let steps = (adx.max(ady) + 255) >> 8;
        if steps <= 0 {
            self.plot_glow((x0 + 128) >> 8, (y0 + 128) >> 8, bright, halo);
            return;
        }
        let sx = dx / steps;
        let sy = dy / steps;
        let mut cx = x0;
        let mut cy = y0;
        for _ in 0..=steps {
            self.plot_glow((cx + 128) >> 8, (cy + 128) >> 8, bright, halo);
            cx += sx;
            cy += sy;
        }
    }
}

#[cfg(feature = "vector_tuning")]
/// Apply separable horizontal + vertical additive CRT bloom halo to an RGBA8 framebuffer.
///
/// Zero-cost no-op when `level == 0`.
fn apply_bloom_rgba(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    level: u8,
    scratch: &mut Vec<u8>,
) {
    let (radius, strength): (usize, u16) = match level {
        1 => (1, 102), // Low (~40%)
        2 => (2, 166), // Medium (~65%)
        3 => (3, 224), // High (~88%)
        _ => return,
    };
    let Some(byte_len) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
        return;
    };
    if width == 0 || height == 0 || rgba.len() < byte_len {
        return;
    }

    scratch.resize(byte_len, 0);
    let src_px = rgba[..byte_len].as_chunks::<4>().0;
    let tmp_px = scratch[..byte_len].as_chunks_mut::<4>().0;

    // Pass 1: fast horizontal sliding sum per row (skips completely dark rows).
    let span = (2 * radius + 1) as u32;
    for y in 0..height {
        let row_off = y * width;
        let src_row = &src_px[row_off..row_off + width];
        let tmp_row = &mut tmp_px[row_off..row_off + width];
        if !src_row.iter().any(|p| p[0] != 0 || p[1] != 0 || p[2] != 0) {
            tmp_row.fill([0, 0, 0, 0xFF]);
            continue;
        }
        for (x, dst) in tmp_row.iter_mut().enumerate() {
            let lo = x.saturating_sub(radius);
            let hi = (x + radius + 1).min(width);
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for px in &src_row[lo..hi] {
                sr += u32::from(px[0]);
                sg += u32::from(px[1]);
                sb += u32::from(px[2]);
            }
            *dst = [(sr / span) as u8, (sg / span) as u8, (sb / span) as u8, 0xFF];
        }
    }

    // Pass 2: vertical blur from `scratch` blended additively back onto `rgba`.
    let tmp_px = scratch[..byte_len].as_chunks::<4>().0;
    let dst_px = rgba[..byte_len].as_chunks_mut::<4>().0;
    for y in 0..height {
        let y_lo = y.saturating_sub(radius);
        let y_hi = (y + radius + 1).min(height);
        let row_off = y * width;
        for x in 0..width {
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for yy in y_lo..y_hi {
                let p = tmp_px[yy * width + x];
                sr += u32::from(p[0]);
                sg += u32::from(p[1]);
                sb += u32::from(p[2]);
            }
            let br = ((sr / span) as u16 * strength) >> 8;
            let bg = ((sg / span) as u16 * strength) >> 8;
            let bb = ((sb / span) as u16 * strength) >> 8;
            if (br | bg | bb) != 0 {
                let dst = &mut dst_px[row_off + x];
                dst[0] = dst[0].saturating_add(br as u8);
                dst[1] = dst[1].saturating_add(bg as u8);
                dst[2] = dst[2].saturating_add(bb as u8);
            }
        }
    }
}

struct Game {
    console: Vectrex,
    data: Vec<u8>,
    digital_stick: bool,
    #[cfg(feature = "overlays")]
    overlay_files: Option<Files>,
    #[cfg(feature = "overlays")]
    overlay: Option<vexemu_overlays::Overlay>,
    #[cfg(feature = "overlays")]
    overlay_opacity: u8,
    #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
    overlay_native: Option<vexemu_overlays::Overlay>,
    #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
    overlay_svg: Option<Vec<u8>>,
    #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
    overlay_svg_size: (u32, u32),
    #[cfg(feature = "gpu-vectors")]
    overlay_dirty: bool,
    #[cfg(feature = "gpu-vectors")]
    gpu_vectors: bool,
    #[cfg(feature = "gpu-vectors")]
    gpu: Option<vexemu_gpu_vectors::GpuVectorRenderer>,
    #[cfg(feature = "gpu-vectors")]
    gpu_failed: bool,
    #[cfg(feature = "gpu-vectors")]
    gpu_sharing: GpuSharing,
    /// Whether frames go to a streaming host as dmabufs: tried while `Unknown`.
    #[cfg(feature = "gpu-vectors")]
    gpu_dmabuf: GpuSharing,
    #[cfg(all(feature = "gpu-vectors", any(target_os = "android", target_os = "macos")))]
    gpu_pictures: forge_app::gpu_picture::GpuPictures,
    /// True when the active host accepts `VEC1` GPU command packets (WebGPU/WebGL2 browser host).
    host_gpu_vectors: bool,
    /// Set on load, reset, and savestate restore so the host GPU clears phosphor trails.
    clear_host_persistence: bool,
    skipped_cpu_raster: bool,
    #[cfg(feature = "vector_tuning")]
    phosphor_mode: PhosphorMode,
    #[cfg(feature = "vector_tuning")]
    phosphor_filter: PhosphorFilter,
    #[cfg(feature = "vector_tuning")]
    line_brightness: u8,
    #[cfg(feature = "vector_tuning")]
    bloom_level: u8,
    #[cfg(feature = "vector_tuning")]
    sw_scale: usize,
    #[cfg(feature = "vector_tuning")]
    scaled_raster: ScaledRasterizer,
    #[cfg(feature = "vector_tuning")]
    bloom_scratch: Vec<u8>,
    #[cfg(all(feature = "vector_tuning", feature = "overlays"))]
    scaled_intensity: Vec<u8>,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let console = Vectrex::from_bytes(game, Settings::default()).map_err(|e| e.to_string())?;
        let mut instance = Self {
            console,
            data: game.to_vec(),
            digital_stick: false,
            #[cfg(feature = "overlays")]
            overlay_files: start.files(OVERLAY),
            #[cfg(feature = "overlays")]
            overlay: None,
            #[cfg(feature = "overlays")]
            overlay_opacity: 100,
            #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
            overlay_native: None,
            #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
            overlay_svg: None,
            #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
            overlay_svg_size: (0, 0),
            #[cfg(feature = "gpu-vectors")]
            overlay_dirty: false,
            #[cfg(feature = "gpu-vectors")]
            gpu_vectors: false,
            #[cfg(feature = "gpu-vectors")]
            gpu: None,
            #[cfg(feature = "gpu-vectors")]
            gpu_failed: false,
            #[cfg(feature = "gpu-vectors")]
            gpu_sharing: GpuSharing::Unknown,
            #[cfg(feature = "gpu-vectors")]
            gpu_dmabuf: GpuSharing::Unknown,
            #[cfg(all(feature = "gpu-vectors", any(target_os = "android", target_os = "macos")))]
            gpu_pictures: forge_app::gpu_picture::GpuPictures::default(),
            host_gpu_vectors: false,
            clear_host_persistence: true,
            skipped_cpu_raster: false,
            #[cfg(feature = "vector_tuning")]
            phosphor_mode: PhosphorMode::Off,
            #[cfg(feature = "vector_tuning")]
            phosphor_filter: PhosphorFilter::new(),
            #[cfg(feature = "vector_tuning")]
            line_brightness: 5,
            #[cfg(feature = "vector_tuning")]
            bloom_level: 0,
            #[cfg(feature = "vector_tuning")]
            sw_scale: 1,
            #[cfg(feature = "vector_tuning")]
            scaled_raster: ScaledRasterizer::default(),
            #[cfg(feature = "vector_tuning")]
            bloom_scratch: Vec::new(),
            #[cfg(all(feature = "vector_tuning", feature = "overlays"))]
            scaled_intensity: Vec::new(),
        };

        let settings = start.settings();
        if let Some(&val) = settings.get(STICK_MODE) {
            instance.digital_stick = val != 0;
        }
        #[cfg(feature = "overlays")]
        if let Some(&op) = settings.get(OVERLAY_OPACITY) {
            instance.overlay_opacity = op.clamp(25, 100) as u8;
        }
        #[cfg(feature = "overlays")]
        if let Some(&choice) = settings.get(OVERLAY) {
            instance.choose_overlay(choice);
        }
        #[cfg(feature = "gpu-vectors")]
        if let Some(&val) = settings.get(GPU_VECTORS) {
            instance.set_gpu_vectors(val != 0);
        }
        #[cfg(feature = "vector_tuning")]
        {
            if let Some(&val) = settings.get(PHOSPHOR) {
                instance.phosphor_mode = PhosphorMode::from_index(val.max(0) as usize);
            }
            if let Some(&val) = settings.get(LINE_BRIGHTNESS) {
                instance.line_brightness = (val.clamp(0, 8) + 1) as u8;
            }
            if let Some(&val) = settings.get(BLOOM_BRIGHTNESS) {
                instance.bloom_level = val.clamp(0, 3) as u8;
            }
            if let Some(&val) = settings.get(SW_RENDER_SCALE) {
                instance.sw_scale = match val {
                    1 => 2,
                    2 => 3,
                    _ => 1,
                };
            }
        }
        Ok(instance)
    }

    #[cfg(feature = "gpu-vectors")]
    fn gpu_tuning(&self) -> vexemu_gpu_vectors::VectorTuning {
        #[cfg(feature = "vector_tuning")]
        {
            let mut t = vexemu_gpu_vectors::VectorTuning::default();
            if !self.phosphor_mode.is_off() {
                t.persistence = f32::from(self.phosphor_mode.blend_percent()) / 100.0;
            }
            if self.line_brightness != 5 {
                t.brightness_scale = f32::from(self.line_brightness) / 5.0;
            }
            t.line_radius = match self.bloom_level {
                1 => 1.15,
                2 => 1.70,
                3 => 2.35,
                _ => t.line_radius,
            };
            t
        }
        #[cfg(not(feature = "vector_tuning"))]
        vexemu_gpu_vectors::VectorTuning::default()
    }

    #[cfg(feature = "gpu-vectors")]
    fn sync_gpu_tuning(&mut self) {
        let tuning = self.gpu_tuning();
        if let Some(gpu) = &mut self.gpu {
            gpu.set_tuning(tuning);
        }
    }

    #[cfg(feature = "gpu-vectors")]
    fn set_gpu_vectors(&mut self, enabled: bool) {
        if self.gpu_vectors != enabled {
            #[cfg(unix)]
            if !enabled && let Some(gpu) = &mut self.gpu {
                gpu.invalidate_shared();
            }
            self.gpu_vectors = enabled;
        }
    }

    #[cfg(feature = "overlays")]
    fn choose_overlay(&mut self, value: i32) {
        let file = self.overlay_files.and_then(|files| files.path(value));
        match file {
            Some(path) => match std::fs::read(&path) {
                Ok(bytes) => {
                    self.overlay = vexemu_overlays::Overlay::from_file(&bytes, WIDTH, HEIGHT)
                        .map_err(|why| {
                            log::warn!(target: "vexemu", "the overlay {}: {why}", path.display());
                        })
                        .ok();
                    #[cfg(feature = "gpu-vectors")]
                    {
                        self.overlay_svg_size = (0, 0);
                        if vexemu_overlays::is_svg(&bytes) {
                            self.overlay_native = None;
                            self.overlay_svg = Some(bytes);
                        } else {
                            self.overlay_svg = None;
                            self.overlay_native =
                                vexemu_overlays::Overlay::from_file_native(&bytes, WIDTH, HEIGHT)
                                    .map_err(|why| {
                                        log::warn!(
                                            target: "vexemu",
                                            "native GPU overlay {}: {why}",
                                            path.display()
                                        );
                                    })
                                    .ok();
                        }
                    }
                }
                Err(why) => {
                    log::warn!(target: "vexemu", "the overlay {}: {why}", path.display());
                    self.overlay = None;
                    #[cfg(feature = "gpu-vectors")]
                    {
                        self.overlay_native = None;
                        self.overlay_svg = None;
                        self.overlay_svg_size = (0, 0);
                    }
                }
            },
            None => {
                self.overlay = None;
                #[cfg(feature = "gpu-vectors")]
                {
                    self.overlay_native = None;
                    self.overlay_svg = None;
                    self.overlay_svg_size = (0, 0);
                }
            }
        }
        #[cfg(feature = "gpu-vectors")]
        {
            self.overlay_dirty = true;
        }
    }

    #[cfg(all(feature = "overlays", feature = "gpu-vectors"))]
    fn upload_gpu_overlay(
        gpu: &mut vexemu_gpu_vectors::GpuVectorRenderer,
        overlay: Option<&vexemu_overlays::Overlay>,
        opacity: u8,
    ) -> Result<(), String> {
        match overlay {
            Some(ov) if opacity == 100 => {
                gpu.set_overlay(Some((ov.width() as u32, ov.height() as u32, ov.pixels())))
            }
            Some(ov) => {
                let modulated = ov.pixels_with_opacity(opacity);
                gpu.set_overlay(Some((ov.width() as u32, ov.height() as u32, &modulated)))
            }
            None => gpu.set_overlay(None),
        }
    }

    #[cfg(feature = "gpu-vectors")]
    fn ensure_gpu(&mut self, width: u32, height: u32, screen: &Screen<'_>) -> bool {
        if self.gpu_failed {
            return false;
        }

        // If an SVG overlay is active, re-rasterize it to the exact native viewport dimensions
        // whenever the window size changes so both vectors and overlay stay 1:1 sharp.
        #[cfg(feature = "overlays")]
        if let Some(svg_bytes) = &self.overlay_svg
            && self.overlay_svg_size != (width, height)
        {
            match vexemu_overlays::Overlay::from_svg(svg_bytes, width as usize, height as usize) {
                Ok(ov) => {
                    self.overlay_native = Some(ov);
                    self.overlay_svg_size = (width, height);
                    self.overlay_dirty = true;
                }
                Err(why) => {
                    log::warn!(target: "vexemu", "SVG overlay rasterization failed: {why}");
                    self.overlay_native = None;
                    self.overlay_svg = None;
                    self.overlay_dirty = true;
                }
            }
        }

        if self.gpu.is_none() {
            let sharing = screen.sharing();
            let pref = sharing.as_ref().map(|s| (s.devices.as_slice(), s.driver));
            match vexemu_gpu_vectors::GpuVectorRenderer::new(pref) {
                Ok(mut renderer) => {
                    renderer.set_tuning(self.gpu_tuning());
                    #[cfg(feature = "overlays")]
                    if let Err(why) = Self::upload_gpu_overlay(
                        &mut renderer,
                        self.overlay_native.as_ref(),
                        self.overlay_opacity,
                    ) {
                        log::warn!(target: "vexemu", "GPU overlay upload failed: {why}");
                    }
                    self.overlay_dirty = false;
                    self.gpu = Some(renderer);
                }
                Err(why) => {
                    log::warn!(
                        target: "vexemu",
                        "GPU vector renderer unavailable ({why}); using CPU path"
                    );
                    self.gpu_failed = true;
                    return false;
                }
            }
        }

        // Negotiate zero-copy Vulkan-to-OpenGL sharing once a window is open (`screen.sharing()`
        // is `None` during pre-window initialization or headless runs).
        if self.gpu_sharing == GpuSharing::Unknown
            && let (Some(gl), Some(gpu)) = (screen.sharing(), &self.gpu)
        {
            let (dev, drv) = gpu.device_uuids();
            self.gpu_sharing = if gpu.can_share() && gl.accepts(dev, drv) {
                log::info!(
                    target: "video",
                    "GPU vector renderer active (zero-copy Vulkan/OpenGL sharing)"
                );
                GpuSharing::On
            } else {
                log::info!(target: "video", "GPU vector renderer active (host pixel upload)");
                GpuSharing::Off
            };
        }

        if self.overlay_dirty {
            self.overlay_dirty = false;
            if let Some(gpu) = &mut self.gpu {
                #[cfg(feature = "overlays")]
                let res = Self::upload_gpu_overlay(
                    gpu,
                    self.overlay_native.as_ref(),
                    self.overlay_opacity,
                );
                #[cfg(not(feature = "overlays"))]
                let res = gpu.set_overlay(None);
                if let Err(why) = res {
                    log::warn!(target: "vexemu", "GPU overlay upload failed: {why}");
                }
            }
        }
        true
    }

    #[cfg(feature = "gpu-vectors")]
    fn present_gpu(&mut self, width: u32, height: u32, screen: &mut Screen<'_>) -> bool {
        if !self.ensure_gpu(width, height, screen) {
            return false;
        }
        let segments = self.console.vector_segments();

        // Android and macOS show the picture from where the GPU drew it (AHardwareBuffer / IOSurface).
        #[cfg(any(target_os = "android", target_os = "macos"))]
        if let Some(gpu) = &mut self.gpu
            && gpu.shows_pictures()
            && self.gpu_pictures.wanted(screen)
        {
            let shown = match gpu.render_picture(width, height, segments) {
                Ok(Some(picture)) => self.gpu_pictures.show(screen, picture),
                Ok(None) => Ok(()),
                Err(why) => {
                    self.gpu_pictures.give_up(screen);
                    Err(why)
                }
            };
            match shown {
                Ok(()) => return true,
                Err(why) => {
                    log::warn!(target: "video", "GPU vector pictures are copied from now on: {why}");
                }
            }
        }

        // A host that streams the game takes each frame where the GPU drew it.
        #[cfg(unix)]
        if self.gpu_dmabuf != GpuSharing::Off
            && screen.accepts_dmabuf()
            && let Some(gpu) = &mut self.gpu
        {
            let shown = if gpu.can_dmabuf() {
                gpu.render_dmabuf(width, height, segments).and_then(|frame| {
                    screen.dmabuf(DmabufPicture {
                        fd: frame.fd,
                        size: frame.size,
                        offset: 0,
                        stride: frame.stride,
                        drm_format: DRM_FORMAT_ABGR8888,
                        modifier: DRM_FORMAT_MOD_LINEAR,
                    })
                })
            } else {
                Err("Vulkan dmabuf export unavailable".into())
            };
            match shown {
                Ok(()) => {
                    if self.gpu_dmabuf == GpuSharing::Unknown {
                        log::info!(target: "video", "GPU vector renderer active (zero-copy dmabuf)");
                        self.gpu_dmabuf = GpuSharing::On;
                    }
                    return true;
                }
                Err(why) => {
                    log::warn!(target: "video", "GPU vector dmabuf stopped ({why}); using pixels");
                    gpu.invalidate_dmabuf();
                    self.gpu_dmabuf = GpuSharing::Off;
                }
            }
        }

        #[cfg(unix)]
        if self.gpu_sharing == GpuSharing::On
            && let Some(gpu) = &mut self.gpu
        {
            match gpu.render_shared(width, height, segments) {
                Ok(frame) => {
                    let imported = if frame.buffers.is_empty() {
                        Ok(())
                    } else {
                        screen.share(
                            frame
                                .buffers
                                .into_iter()
                                .map(|b| SharedBuffer {
                                    id: b.id,
                                    memory: b.memory,
                                    allocation: b.allocation,
                                    size: b.size,
                                    dedicated: b.dedicated,
                                    ready: b.ready,
                                    released: b.released,
                                })
                                .collect(),
                        )
                    };
                    let shown = imported.and_then(|()| {
                        screen.shared(SharedPicture {
                            id: frame.id,
                            size: (frame.width, frame.height),
                            offset: 0,
                            stride: frame.stride,
                        })
                    });
                    if let Err(why) = shown {
                        log::warn!(
                            target: "video",
                            "GPU vector sharing stopped ({why}); falling back to pixel upload"
                        );
                        gpu.invalidate_shared();
                        self.gpu_sharing = GpuSharing::Off;
                    } else {
                        return true;
                    }
                }
                Err(why) => {
                    log::warn!(
                        target: "video",
                        "GPU vector shared render failed ({why}); falling back to pixel upload"
                    );
                    gpu.invalidate_shared();
                    self.gpu_sharing = GpuSharing::Off;
                }
            }
        }

        if let Some(gpu) = &mut self.gpu {
            let into = screen.pixels(width, height);
            match gpu.render_pixels(width, height, segments, into) {
                Ok(()) => return true,
                Err(why) => {
                    log::warn!(
                        target: "vexemu",
                        "GPU vector render failed ({why}); falling back to CPU path"
                    );
                    self.gpu_failed = true;
                }
            }
        }
        false
    }

    /// Serializes the current frame's resolution-independent `VectorSegment` list and active CRT
    /// tuning parameters into a zero-allocation `VEC1` binary packet for host WebGPU/WebGL2
    /// presentation.
    fn write_vec1_packet(&self, out: &mut Vec<u8>) {
        let segments = self.console.vector_segments();
        let active_count = segments
            .iter()
            .filter(|seg| Z_TO_BRIGHTNESS[usize::from(seg.intensity & 0x7F)] != 0)
            .count();
        out.reserve(VEC1_HEADER_BYTES + active_count * VEC1_SEGMENT_BYTES);

        #[cfg(feature = "vector_tuning")]
        let (persistence, brightness_scale, bloom_level) = {
            let persistence = if self.phosphor_mode.is_off() {
                VEC1_DEFAULT_PERSISTENCE
            } else {
                f32::from(self.phosphor_mode.blend_percent()) / 100.0
            };
            let brightness_scale = f32::from(self.line_brightness) / 5.0;
            let bloom_level = f32::from(self.bloom_level);
            (persistence, brightness_scale, bloom_level)
        };
        #[cfg(not(feature = "vector_tuning"))]
        let (persistence, brightness_scale, bloom_level) =
            (VEC1_DEFAULT_PERSISTENCE, 1.0f32, 0.0f32);

        let flags = if self.clear_host_persistence { VEC1_FLAG_CLEAR_PERSISTENCE } else { 0 };
        out.extend_from_slice(&VEC1_FORMAT);
        out.extend_from_slice(&VEC1_VERSION.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(active_count as u32).to_le_bytes());
        out.extend_from_slice(&(MAX_COORD as f32).to_le_bytes());
        out.extend_from_slice(&persistence.to_le_bytes());
        out.extend_from_slice(&brightness_scale.to_le_bytes());
        out.extend_from_slice(&VEC1_DEFAULT_LINE_RADIUS.to_le_bytes());
        out.extend_from_slice(&bloom_level.to_le_bytes());
        for c in VEC1_PHOSPHOR_P4 {
            out.extend_from_slice(&c.to_le_bytes());
        }

        for seg in segments {
            let bright = Z_TO_BRIGHTNESS[usize::from(seg.intensity & 0x7F)];
            if bright == 0 {
                continue;
            }
            let norm = f32::from(bright) / 255.0;
            for v in
                [seg.x0 as f32, seg.y0 as f32, seg.x1 as f32, seg.y1 as f32, norm, 0.0, 0.0, 0.0]
            {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn controller_from(input: &Input, digital_stick: bool) -> Controller {
        let b = input.buttons;
        let up = (b & (1 << 0)) != 0;
        let down = (b & (1 << 1)) != 0;
        let left = (b & (1 << 2)) != 0;
        let right = (b & (1 << 3)) != 0;

        // Use analog left stick when deflected beyond a small deadzone; otherwise D-pad / keys.
        // forge-app axes: axes[0] = +X right, axes[1] = +Y up (matching Vectrex polarity).
        let dead = 3_200i16;
        let x = if input.axes[0].abs() > dead {
            if digital_stick {
                if input.axes[0] < 0 { -127 } else { 127 }
            } else {
                (i32::from(input.axes[0]) >> 8).clamp(-127, 127) as i8
            }
        } else if left && !right {
            -127
        } else if right && !left {
            127
        } else {
            0
        };
        let y = if input.axes[1].abs() > dead {
            if digital_stick {
                if input.axes[1] < 0 { -127 } else { 127 }
            } else {
                (i32::from(input.axes[1]) >> 8).clamp(-127, 127) as i8
            }
        } else if down && !up {
            -127
        } else if up && !down {
            127
        } else {
            0
        };

        let mut buttons = 0u8;
        if (b & (1 << 4)) != 0 {
            buttons |= button::B1;
        }
        if (b & (1 << 5)) != 0 {
            buttons |= button::B2;
        }
        if (b & (1 << 6)) != 0 {
            buttons |= button::B3;
        }
        if (b & ((1 << 7) | (1 << 8))) != 0 {
            buttons |= button::B4;
        }
        Controller { x, y, buttons }
    }
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        let cart = self.console.cartridge();
        let desc = match cart.header_title() {
            Some(title) => format!("{title} ({})", cart.description()),
            None => cart.description(),
        };
        ("Cartridge", desc)
    }

    fn axes(&self) -> &'static [Axis] {
        &AXES
    }

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        let p1 = Self::controller_from(&input[0], self.digital_stick);
        let p2 = Self::controller_from(&input[1], self.digital_stick);
        let held = Held { ports: [p1, p2] };

        #[cfg(feature = "gpu-vectors")]
        let use_gpu = self.host_gpu_vectors || (self.gpu_vectors && !self.gpu_failed);
        #[cfg(not(feature = "gpu-vectors"))]
        let use_gpu = self.host_gpu_vectors;

        #[cfg(feature = "vector_tuning")]
        let use_scaled_sw = !use_gpu && self.sw_scale > 1;
        #[cfg(not(feature = "vector_tuning"))]
        let use_scaled_sw = false;

        let skip_1x = use_gpu || use_scaled_sw;
        self.skipped_cpu_raster = skip_1x;
        self.console.run_frame_with_raster(held, !skip_1x);
        #[cfg(feature = "vector_tuning")]
        if use_scaled_sw {
            let segments = self.console.vector_segments();
            self.scaled_raster.rasterize_frame(segments, self.sw_scale);
        }
        Ok(())
    }

    fn reset(&mut self) -> bool {
        self.console.reset();
        self.clear_host_persistence = true;
        #[cfg(feature = "gpu-vectors")]
        if let Some(gpu) = &mut self.gpu {
            gpu.clear_persistence();
        }
        #[cfg(feature = "vector_tuning")]
        {
            self.phosphor_filter.reset();
            self.scaled_raster.reset();
        }
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        if let Some(buf) = screen.gpu_packet(VEC1_FORMAT, (WIDTH as u32, HEIGHT as u32)) {
            self.host_gpu_vectors = true;
            self.write_vec1_packet(buf);
            self.clear_host_persistence = false;
            return Ok(());
        }
        self.host_gpu_vectors = false;

        #[cfg(feature = "gpu-vectors")]
        if self.gpu_vectors {
            let (raw_w, raw_h) = screen.viewport().unwrap_or((WIDTH as u32, HEIGHT as u32));
            let (w, h) = vexemu_gpu_vectors::clamp_dimensions(raw_w, raw_h);
            if self.present_gpu(w, h, screen) {
                return Ok(());
            }
            if self.skipped_cpu_raster {
                self.console.vector.finish_frame();
                self.skipped_cpu_raster = false;
            }
        }

        // Software integer-upscaled path (2x or 3x) when `vector_tuning` is enabled.
        #[cfg(feature = "vector_tuning")]
        if self.sw_scale > 1 {
            if self.scaled_raster.scale != self.sw_scale {
                let segments = self.console.vector_segments();
                self.scaled_raster.rasterize_frame(segments, self.sw_scale);
            }
            let w = self.scaled_raster.width;
            let h = self.scaled_raster.height;
            let into = screen.pixels(w as u32, h as u32);
            #[cfg(feature = "overlays")]
            if let Some(overlay) = &self.overlay {
                if self.line_brightness != 5 {
                    let gain = u16::from(self.line_brightness);
                    self.scaled_intensity.resize(self.scaled_raster.intensity.len(), 0);
                    for (dst, &src) in
                        self.scaled_intensity.iter_mut().zip(self.scaled_raster.intensity.iter())
                    {
                        *dst = ((u16::from(src) * gain) / 5).min(255) as u8;
                    }
                    overlay.apply_scaled(&self.scaled_intensity, w, h, into, self.overlay_opacity);
                } else {
                    overlay.apply_scaled(
                        &self.scaled_raster.intensity,
                        w,
                        h,
                        into,
                        self.overlay_opacity,
                    );
                }
            } else {
                let gain = u16::from(self.line_brightness);
                for (dst, &v) in
                    into.as_chunks_mut::<4>().0.iter_mut().zip(&self.scaled_raster.intensity)
                {
                    let idx = if gain == 5 {
                        usize::from(v)
                    } else {
                        ((u16::from(v) * gain) / 5).min(255) as usize
                    };
                    *dst = P4_LUT[idx];
                }
            }
            #[cfg(not(feature = "overlays"))]
            {
                let gain = u16::from(self.line_brightness);
                for (dst, &v) in
                    into.as_chunks_mut::<4>().0.iter_mut().zip(&self.scaled_raster.intensity)
                {
                    let idx = if gain == 5 {
                        usize::from(v)
                    } else {
                        ((u16::from(v) * gain) / 5).min(255) as usize
                    };
                    *dst = P4_LUT[idx];
                }
            }
            if self.bloom_level > 0 {
                apply_bloom_rgba(into, w, h, self.bloom_level, &mut self.bloom_scratch);
            }
            if !self.phosphor_mode.is_off() {
                self.phosphor_filter.apply_crt_decay_rgba(into, self.phosphor_mode.blend_percent());
            }
            return Ok(());
        }

        if self.skipped_cpu_raster {
            self.console.vector.finish_frame();
            self.skipped_cpu_raster = false;
        }

        let into = screen.pixels(WIDTH as u32, HEIGHT as u32);
        #[cfg(feature = "overlays")]
        let applied_overlay = if let Some(overlay) = &self.overlay {
            #[cfg(feature = "vector_tuning")]
            if self.line_brightness != 5 {
                let gain = u16::from(self.line_brightness);
                let src = self.console.intensity_buffer();
                self.scaled_intensity.resize(src.len(), 0);
                for (dst, &v) in self.scaled_intensity.iter_mut().zip(src.iter()) {
                    *dst = ((u16::from(v) * gain) / 5).min(255) as u8;
                }
                overlay.apply_with_opacity(&self.scaled_intensity, into, self.overlay_opacity);
            } else {
                overlay.apply_with_opacity(
                    self.console.intensity_buffer(),
                    into,
                    self.overlay_opacity,
                );
            }
            #[cfg(not(feature = "vector_tuning"))]
            overlay.apply_with_opacity(self.console.intensity_buffer(), into, self.overlay_opacity);
            true
        } else {
            false
        };
        #[cfg(not(feature = "overlays"))]
        let applied_overlay = false;

        if !applied_overlay {
            into.copy_from_slice(self.console.framebuffer());
            #[cfg(feature = "vector_tuning")]
            if self.line_brightness != 5 {
                let gain = u16::from(self.line_brightness);
                for px in into.as_chunks_mut::<4>().0 {
                    if (px[0] | px[1] | px[2]) != 0 {
                        px[0] = ((u16::from(px[0]) * gain) / 5).min(255) as u8;
                        px[1] = ((u16::from(px[1]) * gain) / 5).min(255) as u8;
                        px[2] = ((u16::from(px[2]) * gain) / 5).min(255) as u8;
                    }
                }
            }
        }

        #[cfg(feature = "vector_tuning")]
        {
            if self.bloom_level > 0 {
                apply_bloom_rgba(into, WIDTH, HEIGHT, self.bloom_level, &mut self.bloom_scratch);
            }
            if !self.phosphor_mode.is_off() {
                self.phosphor_filter.apply_crt_decay_rgba(into, self.phosphor_mode.blend_percent());
            }
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        3.0 / 4.0
    }

    fn sound(&self) -> &[i16] {
        self.console.audio_samples()
    }

    fn sound_rate(&self) -> f64 {
        f64::from(AUDIO_RATE)
    }

    fn frame_rate(&self) -> f64 {
        FRAME_RATE
    }

    fn set(&mut self, setting: usize, value: i32) {
        if setting == STICK_MODE {
            self.digital_stick = value != 0;
            return;
        }
        #[cfg(feature = "overlays")]
        if setting == OVERLAY {
            self.choose_overlay(value);
            return;
        }
        #[cfg(feature = "overlays")]
        if setting == OVERLAY_OPACITY {
            self.overlay_opacity = value.clamp(25, 100) as u8;
            #[cfg(feature = "gpu-vectors")]
            {
                self.overlay_dirty = true;
            }
            return;
        }
        #[cfg(feature = "gpu-vectors")]
        if setting == GPU_VECTORS {
            self.set_gpu_vectors(value != 0);
            return;
        }
        #[cfg(feature = "vector_tuning")]
        if setting == PHOSPHOR {
            self.phosphor_mode = PhosphorMode::from_index(value.max(0) as usize);
            if self.phosphor_mode.is_off() {
                self.phosphor_filter.reset();
            }
            #[cfg(feature = "gpu-vectors")]
            self.sync_gpu_tuning();
            return;
        }
        #[cfg(feature = "vector_tuning")]
        if setting == LINE_BRIGHTNESS {
            self.line_brightness = (value.clamp(0, 8) + 1) as u8;
            #[cfg(feature = "gpu-vectors")]
            self.sync_gpu_tuning();
            return;
        }
        #[cfg(feature = "vector_tuning")]
        if setting == BLOOM_BRIGHTNESS {
            self.bloom_level = value.clamp(0, 3) as u8;
            if self.bloom_level == 0 {
                self.bloom_scratch.clear();
                self.bloom_scratch.shrink_to_fit();
            }
            #[cfg(feature = "gpu-vectors")]
            self.sync_gpu_tuning();
            return;
        }
        #[cfg(feature = "vector_tuning")]
        if setting == SW_RENDER_SCALE {
            let new_scale = match value {
                1 => 2,
                2 => 3,
                _ => 1,
            };
            if self.sw_scale != new_scale {
                self.sw_scale = new_scale;
                self.phosphor_filter.reset();
                if new_scale == 1 {
                    self.scaled_raster.clear_buffers();
                } else {
                    self.scaled_raster.ensure_scale(new_scale);
                }
            }
            return;
        }
        let _ = (setting, value);
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let res = self.console.load_state(state);
        if res.is_ok() {
            self.clear_host_persistence = true;
            #[cfg(feature = "gpu-vectors")]
            if let Some(gpu) = &mut self.gpu {
                gpu.clear_persistence();
            }
            #[cfg(feature = "vector_tuning")]
            {
                self.phosphor_filter.reset();
                self.scaled_raster.reset();
            }
        }
        res
    }

    fn battery(&self) -> Option<&[u8]> {
        None
    }

    fn system_ram(&mut self) -> Option<&mut [u8]> {
        Some(&mut self.console.ram)
    }
}

/// The core as a front end (libretro, Wasm, multi-core host) takes it.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Files };

/// Desktop metadata (icon and `.desktop` entry).
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "vexemu",
    icon: Some(include_bytes!("../../../packaging/linux/vexemu.png")),
    entry: Some(include_str!("../../../packaging/linux/vexemu.desktop")),
};

/// Desktop entry point.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main(&EMULATOR)
}

/// Android entry point (`NativeActivity`).
#[cfg(all(target_os = "android", feature = "activity"))]
#[allow(unsafe_code, reason = "the activity finds the app by this name")]
#[unsafe(no_mangle)]
fn android_main(app: forge_app::standalone::AndroidApp) {
    forge_app::standalone::android_main(&EMULATOR, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_settings() -> Vec<i32> {
        SETTINGS.iter().map(|s| s.default).collect()
    }

    fn minimal_cart() -> Vec<u8> {
        let mut rom = Vec::new();
        rom.extend_from_slice(b"g GCE 1982\x80\xFD\x0D");
        rom.extend_from_slice(&[0xF8, 0x48, 0x20, 0xD0]);
        rom.extend_from_slice(b"VEX\x80\x00");
        // Wait_Recal + Intensity_7F + Dot_d(0, 0) + loop
        rom.extend_from_slice(&[
            0xBD, 0xF1, 0x92, // JSR Wait_Recal
            0xBD, 0xF2, 0xA9, // JSR Intensity_7F
            0xCC, 0x00, 0x00, // LDD #$0000
            0xBD, 0xF2, 0xC3, // JSR Dot_d
            0x20, 0xF2, // BRA loop
        ]);
        rom.resize(4096, 0xFF);
        rom
    }

    #[test]
    fn sound_aspect_and_default_monochrome_presentation_match_spec() {
        let defaults = default_settings();
        let start = Start::for_tests(&defaults);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();

        assert_eq!(game.sound().len(), 882 * 2);
        assert!((game.square() - 0.75).abs() < 1e-9);

        let (mut rgba, mut scratch) = (Vec::new(), Vec::new());
        game.present(&mut Screen::in_memory(&mut rgba, &mut scratch)).unwrap();
        assert_eq!(rgba.len(), WIDTH * HEIGHT * 4);
        assert_eq!(rgba, game.console.framebuffer());

        let ram = game.system_ram().expect("system_ram should expose 1 KiB work RAM");
        assert_eq!(ram.len(), vexemu_core::RAM_SIZE);
    }

    #[test]
    fn stick_mode_switches_between_analog_and_digital_snapping() {
        let mut input = Input::default();
        input.axes[0] = 10_000;
        input.axes[1] = -8_000;

        let analog = Game::controller_from(&input, false);
        assert_eq!(analog.x, (10_000i32 >> 8) as i8);
        assert_eq!(analog.y, (-8_000i32 >> 8) as i8);

        let digital = Game::controller_from(&input, true);
        assert_eq!(digital.x, 127);
        assert_eq!(digital.y, -127);

        let mut inside_deadzone = Input::default();
        inside_deadzone.axes[0] = 1_000;
        let dead = Game::controller_from(&inside_deadzone, true);
        assert_eq!(dead.x, 0);
    }

    #[cfg(feature = "vector_tuning")]
    #[test]
    fn vector_tuning_defaults_are_zero_cost_and_enhancements_apply_cleanly() {
        let defaults = default_settings();
        let start = Start::for_tests(&defaults);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();

        assert_eq!(game.phosphor_mode, PhosphorMode::Off);
        assert!(!game.phosphor_filter.has_history());
        assert_eq!(game.line_brightness, 5);
        assert_eq!(game.bloom_level, 0);
        assert_eq!(game.sw_scale, 1);
        assert!(game.bloom_scratch.is_empty());

        let (mut stock, mut scratch) = (Vec::new(), Vec::new());
        game.present(&mut Screen::in_memory(&mut stock, &mut scratch)).unwrap();
        assert_eq!(stock, game.console.framebuffer());

        // Enable 2x software vector rendering: produces crisp 960x1280 RGBA output.
        game.set(SW_RENDER_SCALE, 1);
        game.step(&idle).unwrap();
        let mut scaled = Vec::new();
        game.present(&mut Screen::in_memory(&mut scaled, &mut scratch)).unwrap();
        assert_eq!(scaled.len(), (WIDTH * 2) * (HEIGHT * 2) * 4);

        // Return to 1x and test bloom + phosphor + brightness.
        game.set(SW_RENDER_SCALE, 0);
        game.set(BLOOM_BRIGHTNESS, 2);
        game.set(LINE_BRIGHTNESS, 7); // level 8
        game.set(PHOSPHOR, 4); // 75%
        game.step(&idle).unwrap();
        let mut tuned = Vec::new();
        game.present(&mut Screen::in_memory(&mut tuned, &mut scratch)).unwrap();
        assert_eq!(tuned.len(), WIDTH * HEIGHT * 4);
        assert!(game.phosphor_filter.has_history());

        // Turn off phosphor and bloom: buffers reset cleanly.
        game.set(PHOSPHOR, 0);
        game.set(BLOOM_BRIGHTNESS, 0);
        assert!(!game.phosphor_filter.has_history());
        assert!(game.bloom_scratch.is_empty());
    }

    #[cfg(feature = "overlays")]
    #[test]
    fn player_svg_overlay_tints_presented_frame_and_none_restores_monochrome() {
        let dir = std::env::temp_dir().join(format!("vexemu-svg-test-{}", std::process::id()));
        let overlays = dir.join(vexemu_overlays::FOLDER);
        std::fs::create_dir_all(&overlays).unwrap();
        std::fs::write(
            overlays.join("green.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
                <rect x="0" y="0" width="100" height="100" fill="#00ff00" fill-opacity="0.5"/>
            </svg>"##,
        )
        .unwrap();

        let emu = forge_app::standalone::find_files(&EMULATOR, &dir);
        let defaults: Vec<i32> = emu.settings.iter().map(|s| s.default).collect();
        let start = Start::for_tests(&defaults).with_settings(emu.settings);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();

        game.set(OVERLAY, 1); // green.svg
        let (mut tinted, mut scratch) = (Vec::new(), Vec::new());
        game.present(&mut Screen::in_memory(&mut tinted, &mut scratch)).unwrap();
        assert_ne!(tinted, game.console.framebuffer());

        game.set(OVERLAY_OPACITY, 50);
        let mut half_tinted = Vec::new();
        game.present(&mut Screen::in_memory(&mut half_tinted, &mut scratch)).unwrap();
        assert_ne!(half_tinted, tinted);

        game.set(OVERLAY, 0); // Back to None
        let mut mono = Vec::new();
        game.present(&mut Screen::in_memory(&mut mono, &mut scratch)).unwrap();
        assert_eq!(mono, game.console.framebuffer());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn host_gpu_packet_emits_vec1_segments_and_skips_cpu_rasterization() {
        struct Vec1Host {
            accept: bool,
            pixels: Vec<u8>,
            packet: Vec<u8>,
        }
        impl forge_app::screen::ScreenHost for Vec1Host {
            fn map_pixels(&mut self, width: u32, height: u32) -> &mut [u8] {
                self.pixels.resize(width as usize * height as usize * 4, 0);
                &mut self.pixels
            }
            fn accepts_gpu_packet(&self, format: [u8; 4]) -> bool {
                self.accept && format == VEC1_FORMAT
            }
            fn gpu_packet_buf(
                &mut self,
                format: [u8; 4],
                _size: (u32, u32),
            ) -> Option<&mut Vec<u8>> {
                (self.accept && format == VEC1_FORMAT).then_some(&mut self.packet)
            }
        }

        let defaults = default_settings();
        let start = Start::for_tests(&defaults);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        let mut host = Vec1Host { accept: true, pixels: Vec::new(), packet: Vec::new() };
        let (mut unused, mut scratch) = (Vec::new(), Vec::new());

        // First present sets host_gpu_vectors and marks CLEAR_PERSISTENCE.
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();
        game.present(&mut Screen::with_host(&mut host, &mut unused, &mut scratch)).unwrap();
        assert!(game.host_gpu_vectors);
        assert_eq!(&host.packet[0..4], b"VEC1");
        let flags0 = u32::from_le_bytes(host.packet[8..12].try_into().unwrap());
        assert_eq!(flags0 & VEC1_FLAG_CLEAR_PERSISTENCE, VEC1_FLAG_CLEAR_PERSISTENCE);
        let count0 = u32::from_le_bytes(host.packet[12..16].try_into().unwrap()) as usize;
        assert!(count0 > 0, "Vectrex test cart should emit lit vector segments");
        assert_eq!(host.packet.len(), VEC1_HEADER_BYTES + count0 * VEC1_SEGMENT_BYTES);

        // Next frame skips CPU rasterization and clears the CLEAR_PERSISTENCE flag.
        #[cfg(feature = "vector_tuning")]
        {
            game.set(BLOOM_BRIGHTNESS, 2);
            game.set(LINE_BRIGHTNESS, 6);
            game.set(PHOSPHOR, 4);
        }
        game.step(&idle).unwrap();
        assert!(game.skipped_cpu_raster);
        game.present(&mut Screen::with_host(&mut host, &mut unused, &mut scratch)).unwrap();
        let flags1 = u32::from_le_bytes(host.packet[8..12].try_into().unwrap());
        assert_eq!(flags1 & VEC1_FLAG_CLEAR_PERSISTENCE, 0);
        #[cfg(feature = "vector_tuning")]
        {
            let pers = f32::from_le_bytes(host.packet[20..24].try_into().unwrap());
            let bloom = f32::from_le_bytes(host.packet[32..36].try_into().unwrap());
            assert!((pers - 0.75).abs() < 1e-5);
            assert!((bloom - 2.0).abs() < 1e-5);
        }

        // Disabling host GPU packets mid-run cleanly falls back to CPU RGBA8888 without blanks.
        host.accept = false;
        game.step(&idle).unwrap();
        game.present(&mut Screen::with_host(&mut host, &mut unused, &mut scratch)).unwrap();
        assert!(!game.host_gpu_vectors);
        assert_eq!(host.pixels.len(), WIDTH * HEIGHT * 4);
    }
}
