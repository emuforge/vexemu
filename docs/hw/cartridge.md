# Cartridges and Memory Map

## 16-bit memory map (`crates/vexemu-core/src/lib.rs`)

| Range | Size | Mapping |
|---|---|---|
| `$0000..$7FFF` | 32 KiB | Cartridge ROM (or active 32 KiB bank on 64 KiB `PB6`-banked cartridges) |
| `$8000..$C7FF` | 18 KiB | Unmapped (reads `$FF`) |
| `$C800..$CFFF` | 1 KiB | System RAM (`$C800..$CBFF`, mirrored once at `$CC00..$CFFF`; `$C800..$C87F` reserved for EXEC variables) |
| `$D000..$D7FF` | 16 B | MOS 6522 VIA (16 registers mirrored every 16 bytes) |
| `$D800..$DFFF` | 2 KiB | Unmapped (reads `$FF`) |
| `$E000..$FFFF` | 8 KiB | Built-in EXEC ROM (`$F000..$FFFF` BIOS routines + `$FFF2..$FFFF` MC6809 interrupt vectors) |

## Cartridge formats (`crates/vexemu-core/src/cartridge.rs`)

- **Raw headerless images:** `.vec`, `.bin`, `.rom` (and `.zip` archives via `forge-app`).
- **Title identification:** Lowercase hexadecimal SHA-1 of the raw cartridge ROM bytes, release `0`
  (shared across `vexemu-lab`, `vexemu-libretro` `forge-c` identification, and savestate headers).
- **Standard ROMs (`<= 32 KiB`):** Power-of-two sizes (4, 8, 16, 32 KiB) mirror across
  `$0000..$7FFF` as unconnected EPROM address lines do on hardware; non-power-of-two sizes return
  `$FF` past EOF.
- **64 KiB `PB6` bankswitching:** Cartridges larger than 32 KiB (up to 64 KiB) wire cartridge pin
  35 to VIA `PB6`:
  - `PB6 = 1` (power-on default, or when `DDRB` bit 6 is input with pull-up): maps Bank 0
    (`$0000..$7FFF`).
  - `PB6 = 0` (driven low by the game via `DDRB`/`ORB`): maps Bank 1 (`$8000..$FFFF` in the file).
- **Public GCE header (`$0000+`):** Standard cartridges begin at `$0000` with `"g GCE YYYY"`,
  `$80`, a 2-byte big-endian intro music pointer, one or more `(height, width, y, x, ascii..., $80)`
  title text blocks, `$00`, and executable entry code immediately following the `$00` terminator.

## Sources and known simplifications

- **Sources:** Public GCE Vectrex hardware and programmer documentation.
- **Simplifications:** Retail Vectrex cartridges contain no battery-backed save RAM; homebrew
  mappers with serial EEPROM or bank schemes beyond 64 KiB `PB6` are not yet implemented.
