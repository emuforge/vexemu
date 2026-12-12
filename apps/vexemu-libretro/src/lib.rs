//! vexemu as a dual-export core library: `forge-libretro` (`retro_*`) and `forge-c` (`emuforge_*`).

use std::path::Path;

use forge_c::{Assets, Identity};
use vexemu_core::Cartridge;

fn identify(path: &Path) -> Result<Identity, String> {
    let bytes = forge_c::forge_app::files::read_game(path, vexemu::EMULATOR.files)?;
    let cart = Cartridge::load(&bytes).map_err(|e| e.to_string())?;
    Ok(Identity {
        id: cart.sha1().to_owned(),
        label: cart.header_title().map(str::to_owned),
        ..Identity::default()
    })
}

const ASSETS: Assets = Assets {
    system_id: "vectrex",
    system_name: "Vectrex",
    controller_svg: Some(include_str!("../../../assets/controller/vexemu-controller.svg")),
    controller_layout: Some(include_str!("../../../assets/controller/vexemu-layout.toml")),
    icon_png: Some(include_bytes!("../../../packaging/linux/vexemu.png")),
    license: "MPL-2.0",
    repository: "emuforge/vexemu",
    identify: Some(identify),
};

forge_libretro::export!(vexemu::CORE);
forge_c::export!(vexemu::CORE, ASSETS);
