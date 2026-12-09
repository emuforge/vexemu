# MOS 6522 VIA and Analog Multiplexer

Every peripheral on the GCE Vectrex—the analog CRT deflection integrators, beam blanking,
Z-axis brightness, GI AY-3-8912 sound chip, controller buttons, analog joystick comparator, and
64 KiB cartridge bankswitch line—is driven through a single **MOS 6522 Versatile Interface Adapter
(VIA)** mapped across `$D000–$D7FF` (16 registers mirrored every 16 bytes).

## Pin mapping (`crates/vexemu-core/src/via.rs`)

| VIA pin | Vectrex signal | Function |
|---|---|---|
| `PA0–PA7` (`ORA`/`IRA`) | MC1408 DAC & AY `DA0–DA7` | Signed 8-bit bipolar DAC (`-128..+127`), X integrator input, CD4052B input, and AY-3-8912 data bus |
| `PB0` | `~MUX_EN` | `0` enables the CD4052B sample-and-hold channel selected by `(PB2, PB1)`; `1` holds |
| `PB1`, `PB2` | `SEL0`, `SEL1` | Selects CD4052B channel (`0` = Y S&H, `1` = X/Y offset, `2` = Z intensity, `3` = external audio DAC) and joystick pot (`0` = P1 X, `1` = P1 Y, `2` = P2 X, `3` = P2 Y) |
| `PB3`, `PB4` | AY `BC1`, `BDIR` | PSG bus control (`11` latch address, `10` write data, `01` read data, `00` inactive) |
| `PB5` | `COMPARE` | Analog comparator input: `1` if selected joystick potentiometer > DAC, `0` otherwise |
| `PB6` | Cartridge pin 35 | 64 KiB cartridge bank select (`1` = Bank 0 at reset, `0` = Bank 1) |
| `PB7` | `~RAMP` | `0` integrates X and Y beam deflection; `1` holds beam stationary. Driven automatically by Timer 1 when `ACR` bit 7 = `1` |
| `CA2` (`PCR` bits 3..1) | `~ZERO` | `0` (`$CC`) discharges integrators to `(0, 0)`; `1` (`$CE`/`$EE`) releases them |
| `CB2` (`SR` or `PCR` bits 7..5) | `~BLANK` | `1` turns electron beam ON; `0` blanks beam OFF |

## Timers and Shift Register

- **Timer 1 (`T1C`/`T1L`):** Used as the vector scale timer (`ACR` bit 7 = `1`, one-shot mode).
  Writing `T1CH` pulls `PB7` (`~RAMP`) LOW and integrates until `T1C` underflows, at which point
  `PB7` returns HIGH and `IFR` bit 6 (`T1`) sets.
- **Timer 2 (`T2C`/`T2LL`):** Used by the EXEC (`Wait_Recal`) for the 50 Hz (30,000-cycle) frame
  refresh interval (`IFR` bit 5).
- **Shift Register (`SR`):** Modes 4, 5, and 6 drive `CB2` (`~BLANK`) directly. Mode 6 shifts out
  MSB-first every 2 E-cycles (16 cycles per 8-bit character slice), used for both solid lines
  (`$FF`) and rasterized text (`Print_Str`).
- **Lazy catch-up:** `vexemu-core` advances VIA timers, Shift Register, vector beam, and PSG only
  on `$D000–$D7FF` accesses, IRQ deadlines, and frame boundaries, splitting each catch-up interval
  at exact T1, T2, and SR event edges.
