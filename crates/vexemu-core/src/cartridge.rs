//! GCE Vectrex cartridge loading, SHA-1 identification, and PB6 64 KiB bankswitching.
//!
//! Standard Vectrex cartridges occupy `$0000–$7FFF` (up to 32 KiB). Larger 64 KiB cartridges use
//! VIA Port B bit 6 (`PB6`, cartridge pin 35) to select between two 32 KiB banks.
#![forbid(unsafe_code)]

use std::fmt;

use sha1::{Digest, Sha1};

/// Maximum supported cartridge ROM size (two 32 KiB banks via VIA PB6).
pub const MAX_ROM_SIZE: usize = 65_536;

/// Errors returned when loading a Vectrex cartridge image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CartridgeError {
    /// The file is empty.
    Empty,
    /// The file exceeds the 64 KiB maximum supported size.
    TooLarge(usize),
}

impl fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("cartridge image is empty"),
            Self::TooLarge(n) => {
                write!(f, "cartridge image is {n} bytes (maximum supported is {MAX_ROM_SIZE})")
            }
        }
    }
}

impl std::error::Error for CartridgeError {}

/// Cartridge mapping scheme determined from the ROM size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    /// Standard single-bank cartridge up to 32 KiB mapped into `$0000–$7FFF`.
    Standard,
    /// 64 KiB two-bank cartridge switched by VIA `PB6` (pin 35).
    BankedPb6,
}

/// A loaded Vectrex cartridge ROM.
#[derive(Clone, Debug)]
pub struct Cartridge {
    rom: Vec<u8>,
    /// Pre-expanded 2×32 KiB flat lookup banks (`[0]` = PB6 high / Bank 0, `[1]` = PB6 low / Bank 1),
    /// allowing branchless, bounds-check-free byte fetches on every 6809 cycle.
    banks: Box<[[u8; 32_768]; 2]>,
    mapping: Mapping,
    sha1: String,
    header_title: Option<String>,
}

impl Cartridge {
    /// Load a raw headerless Vectrex ROM image (`.vec`, `.bin`, `.rom`).
    ///
    /// # Errors
    /// Returns [`CartridgeError`] if the image is empty or larger than 64 KiB.
    pub fn load(bytes: &[u8]) -> Result<Self, CartridgeError> {
        if bytes.is_empty() {
            return Err(CartridgeError::Empty);
        }
        if bytes.len() > MAX_ROM_SIZE {
            return Err(CartridgeError::TooLarge(bytes.len()));
        }

        let mapping = if bytes.len() > 32_768 { Mapping::BankedPb6 } else { Mapping::Standard };
        let mirror_mask = if mapping == Mapping::Standard && bytes.len().is_power_of_two() {
            bytes.len() - 1
        } else {
            0
        };

        let mut banks = Box::new([[0xFFu8; 32_768]; 2]);
        match mapping {
            Mapping::Standard => {
                if mirror_mask != 0 {
                    for (offset, dst) in banks[0].iter_mut().enumerate() {
                        *dst = bytes[offset & mirror_mask];
                    }
                } else {
                    banks[0][..bytes.len()].copy_from_slice(bytes);
                }
                banks[1] = banks[0];
            }
            Mapping::BankedPb6 => {
                banks[0].copy_from_slice(&bytes[..32_768]);
                let rem = bytes.len() - 32_768;
                banks[1][..rem].copy_from_slice(&bytes[32_768..]);
            }
        }

        let digest = Sha1::digest(bytes);
        let mut sha1 = String::with_capacity(40);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut sha1, "{b:02x}");
        }

        let header_title = parse_header_title(bytes);

        Ok(Self { rom: bytes.to_vec(), banks, mapping, sha1, header_title })
    }

    /// Returns the lowercase hexadecimal SHA-1 digest of the ROM data.
    #[must_use]
    pub fn sha1(&self) -> &str {
        &self.sha1
    }

    /// Returns the raw ROM bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.rom
    }

    /// Returns the cartridge mapping mode.
    #[must_use]
    pub const fn mapping(&self) -> Mapping {
        self.mapping
    }

    /// Returns the cartridge title parsed from the public GCE header, if present.
    #[must_use]
    pub fn header_title(&self) -> Option<&str> {
        self.header_title.as_deref()
    }

    /// Human-readable description of the cartridge size and mapping for UI display.
    #[must_use]
    pub fn description(&self) -> String {
        let kb = self.rom.len().div_ceil(1024);
        match self.mapping {
            Mapping::Standard => format!("{kb} KiB ROM"),
            Mapping::BankedPb6 => format!("{kb} KiB PB6-banked ROM"),
        }
    }

    /// Read one byte from cartridge space (`addr` in `0x0000..=0x7FFF`).
    ///
    /// `pb6_high` is the effective state of VIA Port B bit 6 (`true` at power-on reset because
    /// `DDRB` resets to input and pin 35 floats/pulls high). For 64 KiB PB6-banked cartridges,
    /// `pb6_high == true` selects Bank 0 (`0x0000..0x8000`) and `pb6_high == false` selects
    /// Bank 1 (`0x8000..0x10000`).
    #[inline(always)]
    #[must_use]
    pub fn read(&self, addr: u16, pb6_high: bool) -> u8 {
        self.banks[usize::from(!pb6_high)][usize::from(addr & 0x7FFF)]
    }
}

/// Extract the first printable title string from a standard GCE cartridge header (`"g GCE ..."`).
///
/// Public GCE header layout (starting at `$0000`):
/// - Copyright string terminated by `$80` (starts with `"g GCE"`)
/// - 2-byte big-endian intro music pointer
/// - One or more title blocks: `(height: i8, width: i8, rel_y: i8, rel_x: i8, ascii..., 0x80)`
/// - Terminated by `0x00`
fn parse_header_title(rom: &[u8]) -> Option<String> {
    if !rom.starts_with(b"g GCE") {
        return None;
    }
    let end_copy = rom.iter().position(|&b| b == 0x80)?;
    let mut pos = end_copy + 1 + 2; // skip 0x80 terminator + 2-byte music pointer
    let mut title = String::new();
    while pos < rom.len() {
        if rom[pos] == 0x00 {
            break;
        }
        // Skip 4-byte (h, w, y, x) header of this text block
        pos += 4;
        if pos >= rom.len() {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        while pos < rom.len() && rom[pos] != 0x80 {
            let b = rom[pos];
            if (0x20..=0x7E).contains(&b) {
                title.push(b as char);
            }
            pos += 1;
        }
        pos += 1; // skip 0x80
        if title.len() > 64 {
            break;
        }
    }
    let trimmed = title.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_oversized_roms_are_rejected() {
        assert_eq!(Cartridge::load(&[]).unwrap_err(), CartridgeError::Empty);
        assert_eq!(
            Cartridge::load(&vec![0; MAX_ROM_SIZE + 1]).unwrap_err(),
            CartridgeError::TooLarge(MAX_ROM_SIZE + 1)
        );
    }

    #[test]
    fn power_of_two_standard_rom_mirrors_across_32k_window() {
        let mut rom = vec![0u8; 4096];
        rom[0x0000] = 0xAA;
        rom[0x0FFF] = 0x55;
        let cart = Cartridge::load(&rom).unwrap();
        assert_eq!(cart.mapping(), Mapping::Standard);
        assert_eq!(cart.read(0x0000, true), 0xAA);
        assert_eq!(cart.read(0x1000, true), 0xAA);
        assert_eq!(cart.read(0x7FFF, true), 0x55);
    }

    #[test]
    fn sixty_four_k_rom_switches_banks_with_pb6() {
        let mut rom = vec![0x11u8; 65_536];
        rom[0x8000..].fill(0x22);
        let cart = Cartridge::load(&rom).unwrap();
        assert_eq!(cart.mapping(), Mapping::BankedPb6);
        assert_eq!(cart.read(0x0100, true), 0x11);
        assert_eq!(cart.read(0x0100, false), 0x22);
    }

    #[test]
    fn gce_header_title_is_parsed_cleanly() {
        let mut rom = Vec::new();
        rom.extend_from_slice(b"g GCE 1982\x80\xFD\x0D");
        rom.extend_from_slice(&[0xF8, 0x50, 0x20, 0xD0]);
        rom.extend_from_slice(b"STAR TREK\x80\x00");
        let cart = Cartridge::load(&rom).unwrap();
        assert_eq!(cart.header_title(), Some("STAR TREK"));
    }
}
