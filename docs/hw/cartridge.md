# Cartridges and Memory Map

## Memory map (`crates/vexemu-core/src/lib.rs`)

| Range | Size | Mapping |
|---|---|---|
| `$0000–$7FFF` | 32 KiB | Cartridge ROM (or active 32 KiB bank on 64 KiB PB6-banked cartridges) |
| `$8000–$C7FF` | 18 KiB | Unmapped (reads `$FF`) |
| `$C800–$CFFF` | 1 KiB | System RAM (`$C800–$CBFF`, mirrored once at `$CC00–$CFFF`) |
| `$D000–$D7FF` | 16 B | MOS 6522 VIA (mirrored every 16 bytes) |
| `$D800–$DFFF` | 2 KiB | Unmapped (reads `$FF`) |
| `$E000–$FFFF` | 8 KiB | Built-in EXEC ROM (`$F000–$FFFF` BIOS routines + MC6809 interrupt vectors) |

## Cartridge formats (`crates/vexemu-core/src/cartridge.rs`)

- **Raw headerless images:** `.vec`, `.bin`, `.rom` (and `.zip` archives via `forge-app`).
- **Title identification:** Lowercase hexadecimal SHA-1 of the raw cartridge ROM bytes, release `0`.
- **Standard ROMs (`<= 32 KiB`):** Power-of-two sizes (4, 8, 16, 32 KiB) mirror across `$0000–$7FFF`
  as unconnected EPROM address lines do on hardware; non-power-of-two sizes return `$FF` past EOF.
- **64 KiB PB6 bankswitching:** Cartridges larger than 32 KiB (up to 64 KiB) map Bank 0
  (`$0000–$7FFF`) when VIA `PB6` is high (the power-on state) and Bank 1 (`$8000–$FFFF` in the file)
  when `PB6` is driven low.
- **Public GCE header:** Standard cartridges begin at `$0000` with `"g GCE YYYY"`, `$80`, a 2-byte
  big-endian intro music pointer, one or more `(height, width, y, x, ascii..., $80)` title text
  blocks, `$00`, and executable entry code immediately following the `$00` terminator.
