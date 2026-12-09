//! The vexemu compatibility lab: forge's lab of stepped consoles, wired to `vexemu-core`.
//!
//! Runs purely monochrome `vexemu-core` with no overlay extra active, per Commandment 8.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use forge_app::files;
use forge_sweep::serde_json::json;
use forge_sweep::{Buttons, Lab, Machine, NotStarted, Notes, Picture};
use vexemu_core::input::button;
use vexemu_core::{
    Cartridge, Console as Vectrex, Controller, FRAME_RATE, HEIGHT, Input, Settings, WIDTH,
};

/// Supported Vectrex cartridge file extensions.
const GAMES: &[&str] = &["vec", "bin", "rom"];

static LAB: Lab = Lab {
    emulator: "vexemu",
    system: "vectrex",
    commit: env!("LAB_COMMIT"),
    games: include_str!("../games.tsv"),
    kinds: GAMES,
    identify,
    start,
};

fn identify(path: &Path) -> Result<String, String> {
    let bytes = files::read_game(path, GAMES)?;
    let cart = Cartridge::load(&bytes).map_err(|e| e.to_string())?;
    Ok(cart.sha1().to_owned())
}

fn start(path: &Path) -> Result<Box<dyn Machine>, NotStarted> {
    let bytes = files::read_game(path, GAMES).map_err(|_| NotStarted::File)?;
    let cart = Cartridge::load(&bytes).map_err(|e| NotStarted::Game(e.to_string()))?;
    let console = Vectrex::from_cartridge(cart, Settings::default());
    Ok(Box::new(Console { console }))
}

struct Console {
    console: Vectrex,
}

fn held(buttons: Buttons) -> Input {
    let Buttons { start, yes, no, right, left, up, down } = buttons;
    let x = if left && !right {
        -127
    } else if right && !left {
        127
    } else {
        0
    };
    let y = if down && !up {
        -127
    } else if up && !down {
        127
    } else {
        0
    };
    let mut b = 0u8;
    if start || yes {
        b |= button::B4;
    }
    if no {
        b |= button::B1;
    }
    let ctrl = Controller { x, y, buttons: b };
    Input { ports: [ctrl, ctrl] }
}

impl Machine for Console {
    fn rate(&self) -> f64 {
        FRAME_RATE
    }

    fn run_frame(&mut self, buttons: Buttons) -> Result<(), String> {
        self.console.run_frame(held(buttons));
        Ok(())
    }

    fn picture(&self) -> Picture {
        Picture { width: WIDTH, height: HEIGHT, rgb: self.console.picture_rgb() }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.console.load_state(state)
    }

    fn notes(&self) -> Option<Notes> {
        let cart = self.console.cartridge();
        let what = json!({
            "mapping": format!("{:?}", cart.mapping()),
            "bytes": cart.bytes().len(),
            "title": cart.header_title(),
        });
        Some(Notes { look: false, what })
    }
}

fn main() -> ExitCode {
    forge_sweep::main(&LAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_games_is_as_it_should_be() {
        forge_sweep::games::check(LAB.games).unwrap();
    }

    fn folder(test: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("vexemu-lab-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_game_runs_and_goes_on_the_same_from_its_state() {
        let folder = folder("steady");
        let game = folder.join("Test (World).vec");
        let mut rom = Vec::new();
        rom.extend_from_slice(b"g GCE 1982\x80\xFD\x0D\xF8\x48\x20\xD0TEST\x80\x00");
        rom.extend_from_slice(&[0xBD, 0xF1, 0x92, 0x20, 0xFB]); // Wait_Recal loop
        rom.resize(4096, 0xFF);
        std::fs::write(&game, rom).unwrap();
        let start_fn = || start(&game).map_err(|why| format!("{why:?}"));
        let found = forge_sweep::steady(&start_fn, 4).unwrap();
        assert!(found.is_steady(), "{found}");
        let _ = std::fs::remove_dir_all(folder);
    }
}
