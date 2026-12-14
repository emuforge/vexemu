# The hardware

How the GCE Vectrex hardware and cartridges work, and how `vexemu-core` emulates them in pure
Rust. Each page documents what the code implements, its register or memory map, step-by-step
hardware flows, its public sources, and any known gaps or approximations.

## Hardware map

```text
                       6 MHz Master Crystal
                                |
                             (/ 4)
                          1.5 MHz E-Clock
                                |
  +-----------------------------+-----------------------------+
  |                                                           |
  |  +-------------------+   $D000..$D7FF   +---------------+ |
  +->|   MC68A09 CPU     |<---------------->| MOS 6522 VIA  |<-+
     |   [hw/cpu.md]     |<---- /IRQ -------| [hw/via.md]   |
     +---+----+----+-----+                  +-+-+---+--+----+
         |    |    |                          | |   |  |
         |    |    |     PB6 (64K Bank) ------+ |   |  | PB3/PB4 (BC1/BDIR)
         |    |    v                            |   |  | + Port A
         |    |  Cartridge ROM ($0000..$7FFF)   |   |  v
         |    |  1 KiB RAM ($C800..$CFFF)       |   | +---------------------+
         |    |  [hw/cartridge.md]              |   | | GI AY-3-8912 PSG +  |
         |    |                                 |   | | 8 Buttons (R14)     |
         |    +--> Built-in EXEC ($E000..$FFFF) |   | | [hw/sound.md]       |
         |         [hw/exec.md]                 |   | +---------------------+
         |                                      |   |
         |         PB5 (Comparator) <-----------+   | Port A -> MC1408 DAC
         |         SEL0/1 -> 4 Analog Pots          | -> CD4052B Mux (Y, Off,
         |         [hw/sound.md]                    |    Z, Audio) + CA2/CB2/PB7
         |                                          v
         |                                  +-------+---------------+
         |                                  | Analog X/Y CRT Beam   |
         |                                  | 480x640 P4 Phosphor   |
         |                                  | [hw/vector.md]        |
         |                                  +-----------------------+
```

## Subsystems

- **[MC68A09 CPU](cpu.md):** 1.5 MHz 8-bit microprocessor (`vex-m6809`), register set, Pages 1 to
  3 opcodes, indexed addressing modes, interrupts, and cycle accounting.
- **[MOS 6522 VIA and analog multiplexer](via.md):** `$D000..$D7FF` register and pin map, Timers
  1 and 2, Shift Register blanking modes, CD4052B sample-and-hold, and step-by-step vector drawing
  walkthrough.
- **[Analog vector display and phosphor CRT](vector.md):** Continuous 1.5 MHz X/Y deflection
  integrators, zeroing, blanking, Z intensity, `480x640` P4 rasterization, sparse persistence, and
  optional overlay / GPU vector plug points.
- **[Sound and controllers](sound.md):** GI AY-3-8912 PSG (`forge-ym2149`), external CD4052B audio
  DAC, 44.1 kHz resampling, active-LOW button matrix, and analog joystick comparator walkthrough.
- **[Cartridges and memory map](cartridge.md):** Full 16-bit memory map, `.vec`/`.bin`/`.rom`
  mirroring, 64 KiB `PB6` bankswitching, and GCE cartridge header format.
- **[Built-in EXEC BIOS replacement](exec.md):** Clean-room `$F000..$FFFF` EXEC entry points,
  generated trig/note tables, 5x7 raster font, `forge-firmware` boundary observations, and open
  gaps.
