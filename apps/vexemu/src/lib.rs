//! vexemu's standalone mode. The app shell is forge's: this defines the GCE Vectrex's controls,
//! settings, file formats, and joins `vexemu-core` (plus optional extras `vexemu-overlays` and
//! `vexemu-gpu-vectors`) to `forge-app`.
//!
//! Exposed as a library so Android, libretro, WebAssembly, and multi-core front ends all reuse
//! the exact same [`CORE`] and [`EMULATOR`].
#![deny(unsafe_code)]

use forge_app::screen::Screen;
#[cfg(all(feature = "gpu-vectors", unix))]
use forge_app::screen::{SharedBuffer, SharedPicture};
#[cfg(feature = "overlays")]
use forge_app::standalone::Files;
#[cfg(any(feature = "overlays", feature = "gpu-vectors"))]
use forge_app::standalone::Values;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Input, Opens, PLAYERS, Setting, Start,
};
use vexemu_core::input::button;
use vexemu_core::{
    AUDIO_RATE, Console as Vectrex, Controller, FRAME_RATE, HEIGHT, Input as Held, Settings, WIDTH,
};

const fn btn(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// Vectrex hand controller buttons mapped to the standard emuforge gamepad layout.
///
/// The Vectrex controller has an analog joystick plus four pushbuttons (`1`–`4`, left to right).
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

#[cfg(all(feature = "gpu-vectors", feature = "overlays"))]
const GPU_VECTORS: usize = 0;
#[cfg(all(feature = "gpu-vectors", feature = "overlays"))]
const OVERLAY: usize = 1;
#[cfg(all(feature = "gpu-vectors", feature = "overlays"))]
static SETTINGS: [Setting; 2] = [
    Setting {
        name: "gpu_vectors",
        label: "GPU vectors",
        values: Values::Toggle,
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: false,
    },
    Setting {
        name: "overlay",
        label: "Overlay",
        values: Values::Files(Files::new(&vexemu_overlays::NAMES, vexemu_overlays::FOLDER)),
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
        per_game: true,
    },
];

#[cfg(all(feature = "gpu-vectors", not(feature = "overlays")))]
const GPU_VECTORS: usize = 0;
#[cfg(all(feature = "gpu-vectors", not(feature = "overlays")))]
static SETTINGS: [Setting; 1] = [Setting {
    name: "gpu_vectors",
    label: "GPU vectors",
    values: Values::Toggle,
    default: 0,
    at_reset: false,
    on_controls: false,
    excludes: "",
    per_game: false,
}];

#[cfg(all(not(feature = "gpu-vectors"), feature = "overlays"))]
const OVERLAY: usize = 0;
#[cfg(all(not(feature = "gpu-vectors"), feature = "overlays"))]
static SETTINGS: [Setting; 1] = [Setting {
    name: "overlay",
    label: "Overlay",
    values: Values::Files(Files::new(&vexemu_overlays::NAMES, vexemu_overlays::FOLDER)),
    default: 0,
    at_reset: false,
    on_controls: false,
    excludes: "",
    per_game: true,
}];

#[cfg(all(not(feature = "gpu-vectors"), not(feature = "overlays")))]
static SETTINGS: [Setting; 0] = [];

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
Buttons 1–4: west (1), north (2), south (3), east or Start/Enter (4)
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

struct Game {
    console: Vectrex,
    data: Vec<u8>,
    #[cfg(feature = "overlays")]
    overlay_files: Option<Files>,
    #[cfg(feature = "overlays")]
    overlay: Option<vexemu_overlays::Overlay>,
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
    #[cfg(feature = "gpu-vectors")]
    skipped_cpu_raster: bool,
}

impl Game {
    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let console = Vectrex::from_bytes(game, Settings::default()).map_err(|e| e.to_string())?;
        #[allow(unused_mut)]
        let mut instance = Self {
            console,
            data: game.to_vec(),
            #[cfg(feature = "overlays")]
            overlay_files: start.files(OVERLAY),
            #[cfg(feature = "overlays")]
            overlay: None,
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
            skipped_cpu_raster: false,
        };
        #[cfg(any(feature = "overlays", feature = "gpu-vectors"))]
        {
            let settings = start.settings();
            #[cfg(feature = "gpu-vectors")]
            if let Some(&val) = settings.get(GPU_VECTORS) {
                instance.set_gpu_vectors(val != 0);
            }
            #[cfg(feature = "overlays")]
            if let Some(&choice) = settings.get(OVERLAY) {
                instance.choose_overlay(choice);
            }
        }
        #[cfg(all(not(feature = "overlays"), not(feature = "gpu-vectors")))]
        let _ = start;
        Ok(instance)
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
                    #[cfg(feature = "overlays")]
                    if let Some(ov) = &self.overlay_native
                        && let Err(why) = renderer.set_overlay(Some((
                            ov.width() as u32,
                            ov.height() as u32,
                            ov.pixels(),
                        )))
                    {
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
                let res = match &self.overlay_native {
                    Some(ov) => {
                        gpu.set_overlay(Some((ov.width() as u32, ov.height() as u32, ov.pixels())))
                    }
                    None => gpu.set_overlay(None),
                };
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

    fn controller_from(input: &Input) -> Controller {
        let b = input.buttons;
        let up = (b & (1 << 0)) != 0;
        let down = (b & (1 << 1)) != 0;
        let left = (b & (1 << 2)) != 0;
        let right = (b & (1 << 3)) != 0;

        // Use analog left stick when deflected beyond a small deadzone; otherwise D-pad / keys.
        // forge-app axes: axes[0] = +X right, axes[1] = +Y up (matching Vectrex polarity!).
        let dead = 3_200i16;
        let x = if input.axes[0].abs() > dead {
            (i32::from(input.axes[0]) >> 8).clamp(-127, 127) as i8
        } else if left && !right {
            -127
        } else if right && !left {
            127
        } else {
            0
        };
        let y = if input.axes[1].abs() > dead {
            (i32::from(input.axes[1]) >> 8).clamp(-127, 127) as i8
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

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        let p1 = Self::controller_from(&input[0]);
        let p2 = Self::controller_from(&input[1]);
        #[cfg(feature = "gpu-vectors")]
        {
            let use_gpu = self.gpu_vectors && !self.gpu_failed;
            self.skipped_cpu_raster = use_gpu;
            self.console.run_frame_with_raster(Held { ports: [p1, p2] }, !use_gpu);
        }
        #[cfg(not(feature = "gpu-vectors"))]
        self.console.run_frame(Held { ports: [p1, p2] });
        Ok(())
    }

    fn reset(&mut self) -> bool {
        self.console.reset();
        #[cfg(feature = "gpu-vectors")]
        if let Some(gpu) = &mut self.gpu {
            gpu.clear_persistence();
        }
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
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
        } else if self.skipped_cpu_raster {
            self.console.vector.finish_frame();
            self.skipped_cpu_raster = false;
        }

        let into = screen.pixels(WIDTH as u32, HEIGHT as u32);
        #[cfg(feature = "overlays")]
        if let Some(overlay) = &self.overlay {
            overlay.apply(self.console.intensity_buffer(), into);
            return Ok(());
        }
        into.copy_from_slice(self.console.framebuffer());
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
        #[cfg(feature = "gpu-vectors")]
        if setting == GPU_VECTORS {
            self.set_gpu_vectors(value != 0);
            return;
        }
        #[cfg(feature = "overlays")]
        if setting == OVERLAY {
            self.choose_overlay(value);
            return;
        }
        let _ = (setting, value);
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let res = self.console.load_state(state);
        #[cfg(feature = "gpu-vectors")]
        if res.is_ok()
            && let Some(gpu) = &mut self.gpu
        {
            gpu.clear_persistence();
        }
        res
    }

    fn battery(&self) -> Option<&[u8]> {
        None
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
        let defaults = vec![0i32; SETTINGS.len()];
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
        let defaults = vec![0i32; emu.settings.len()];
        let start = Start::for_tests(&defaults).with_settings(emu.settings);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();

        game.set(OVERLAY, 1); // green.svg
        let (mut tinted, mut scratch) = (Vec::new(), Vec::new());
        game.present(&mut Screen::in_memory(&mut tinted, &mut scratch)).unwrap();
        assert_ne!(tinted, game.console.framebuffer());

        game.set(OVERLAY, 0); // Back to None
        let mut mono = Vec::new();
        game.present(&mut Screen::in_memory(&mut mono, &mut scratch)).unwrap();
        assert_eq!(mono, game.console.framebuffer());

        let _ = std::fs::remove_dir_all(dir);
    }
}
