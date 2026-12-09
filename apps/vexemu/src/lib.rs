//! vexemu's standalone mode. The app shell is forge's: this defines the GCE Vectrex's controls,
//! settings, file formats, and joins `vexemu-core` (plus the optional `vexemu-overlays` extra) to
//! `forge-app`.
//!
//! Exposed as a library so Android, libretro, WebAssembly, and multi-core front ends all reuse
//! the exact same [`CORE`] and [`EMULATOR`].
#![deny(unsafe_code)]

use forge_app::screen::Screen;
#[cfg(feature = "overlays")]
use forge_app::standalone::Files;
#[cfg(feature = "overlays")]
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

#[cfg(feature = "overlays")]
const OVERLAY: usize = 0;

#[cfg(feature = "overlays")]
static SETTINGS: [Setting; 1] = [Setting {
    name: "overlay",
    label: "Overlay",
    values: Values::Files(Files::new(&vexemu_overlays::NAMES, vexemu_overlays::FOLDER)),
    default: 0,
    at_reset: false,
    on_controls: false,
    excludes: "",
}];

#[cfg(not(feature = "overlays"))]
static SETTINGS: [Setting; 0] = [];

/// What `forge-app` runs.
pub static EMULATOR: Emulator = Emulator {
    name: "vexemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["vec", "bin", "rom"],
    buttons: &BUTTONS,
    own_screen: false,
    settings: &SETTINGS,
    help: "\
Joystick: left analog stick, D-pad, or arrow keys / W A S D
Buttons 1–4: west (1), north (2), south (3), east or Start/Enter (4)
Overlays: choose a built-in color filter in Settings -> Overlay, or place .ovr/.png files in overlays/",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

struct Game {
    console: Vectrex,
    data: Vec<u8>,
    #[cfg(feature = "overlays")]
    overlay_files: Option<Files>,
    #[cfg(feature = "overlays")]
    overlay: Option<vexemu_overlays::Overlay>,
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
        };
        #[cfg(feature = "overlays")]
        {
            let settings = start.settings();
            if let Some(&choice) = settings.get(OVERLAY) {
                instance.choose_overlay(choice);
            }
        }
        #[cfg(not(feature = "overlays"))]
        let _ = start;
        Ok(instance)
    }

    #[cfg(feature = "overlays")]
    fn choose_overlay(&mut self, value: i32) {
        let choice = usize::try_from(value).unwrap_or_default();
        let file = self.overlay_files.and_then(|files| files.path(value));
        self.overlay = match file {
            Some(path) => std::fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| vexemu_overlays::Overlay::from_file(&bytes, WIDTH, HEIGHT))
                .map_err(|why| {
                    log::warn!(target: "vexemu", "the overlay {}: {why}", path.display());
                })
                .ok(),
            None => vexemu_overlays::Overlay::builtin(choice, WIDTH, HEIGHT),
        };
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
        self.console.run_frame(Held { ports: [p1, p2] });
        Ok(())
    }

    fn reset(&mut self) -> bool {
        self.console.reset();
        true
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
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
        #[cfg(feature = "overlays")]
        if setting == OVERLAY {
            self.choose_overlay(value);
        }
        #[cfg(not(feature = "overlays"))]
        let _ = (setting, value);
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.console.load_state(state)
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
        let start = Start::for_tests(&[0]);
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
    fn choosing_overlay_tints_presented_frame_and_none_restores_monochrome() {
        let start = Start::for_tests(&[0]);
        let mut game = Game::load(&minimal_cart(), &start).unwrap();
        let idle = [Input::default(); PLAYERS];
        game.step(&idle).unwrap();
        game.step(&idle).unwrap();

        game.set(OVERLAY, 3); // Green phosphor overlay
        let (mut tinted, mut scratch) = (Vec::new(), Vec::new());
        game.present(&mut Screen::in_memory(&mut tinted, &mut scratch)).unwrap();
        assert_ne!(tinted, game.console.framebuffer());

        game.set(OVERLAY, 0); // Back to None
        let mut mono = Vec::new();
        game.present(&mut Screen::in_memory(&mut mono, &mut scratch)).unwrap();
        assert_eq!(mono, game.console.framebuffer());
    }
}
