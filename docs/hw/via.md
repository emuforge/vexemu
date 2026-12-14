# MOS 6522 VIA and Analog Multiplexer

Every peripheral on the GCE Vectrex (the analog CRT deflection integrators, beam blanking, Z-axis
brightness, GI AY-3-8912 sound chip, controller buttons, analog joystick comparator, and 64 KiB
cartridge bankswitch line) is driven through a single **MOS 6522 Versatile Interface Adapter (VIA)**
mapped across `$D000..$D7FF` (16 registers mirrored every 16 bytes).

## Register map (`$D000..$D00F`, mirrored through `$D7FF`)

| Offset | Register | Role on Vectrex |
|---|---|---|
| `$0` | `ORB` / `IRB` | Port B output/input: `~MUX_EN` (`PB0`), `SEL0..1` (`PB1..2`), AY `BC1`/`BDIR` (`PB3..4`), `COMPARE` (`PB5`), 64K bank (`PB6`), `~RAMP` (`PB7`) |
| `$1` / `$F` | `ORA` / `IRA` | Port A output/input (with / without handshake): MC1408 8-bit bipolar DAC and AY-3-8912 `DA0..DA7` |
| `$2` / `$3` | `DDRB` / `DDRA` | Data direction registers (`1` = output, `0` = input; EXEC sets `DDRB = $DF` so `PB5` is input and `DDRA = $FF`) |
| `$4`..`$7` | `T1C-L/H`, `T1L-L/H` | Timer 1 counter and latch (vector scale timer; writing `T1CH` starts one-shot ramp on `PB7`) |
| `$8`..`$9` | `T2C-L/H` | Timer 2 counter and low latch (50 Hz 30,000-cycle refresh interval in `Wait_Recal`) |
| `$A` | `SR` | 8-bit Shift Register driving `CB2` (`~BLANK`) in Modes 4, 5, and 6 |
| `$B` | `ACR` | Auxiliary Control Register (bit 7 = T1 `PB7` output, bits 4..2 = SR mode, typically `$98`) |
| `$C` | `PCR` | Peripheral Control Register (`CA2` bits 3..1 = `~ZERO`; `CB2` bits 7..5 = manual `~BLANK`) |
| `$D` / `$E` | `IFR` / `IER` | Interrupt Flag and Interrupt Enable registers (`IFR & IER & $7F` drives MC6809 `/IRQ`) |

## Pin mapping (`crates/vexemu-core/src/via.rs`)

| VIA pin | Vectrex signal | Function |
|---|---|---|
| `PA0..PA7` (`ORA`/`IRA`) | MC1408 DAC & AY `DA0..DA7` | Signed 8-bit bipolar DAC (`-128..+127`), X integrator input, CD4052B input, and AY-3-8912 data bus |
| `PB0` | `~MUX_EN` | `0` enables the CD4052B sample-and-hold channel selected by `(PB2, PB1)`; `1` holds |
| `PB1`, `PB2` | `SEL0`, `SEL1` | Selects CD4052B channel (`0` = Y S&H, `1` = X/Y offset, `2` = Z intensity, `3` = external audio DAC) and joystick pot (`0` = P1 X, `1` = P1 Y, `2` = P2 X, `3` = P2 Y) |
| `PB3`, `PB4` | AY `BC1`, `BDIR` | PSG bus control (`11` latch address, `10` write data, `01` read data, `00` inactive) |
| `PB5` | `COMPARE` | Analog comparator input: `1` if selected joystick potentiometer > DAC, `0` otherwise |
| `PB6` | Cartridge pin 35 | 64 KiB cartridge bank select (`1` = Bank 0 at reset, `0` = Bank 1) |
| `PB7` | `~RAMP` | `0` integrates X and Y beam deflection; `1` holds beam stationary. Driven automatically by Timer 1 when `ACR` bit 7 = `1` |
| `CA2` (`PCR` bits 3..1) | `~ZERO` | `0` (`$CC`) discharges integrators to `(0, 0)`; `1` (`$CE`/`$EE`) releases them |
| `CB2` (`SR` or `PCR` bits 7..5) | `~BLANK` | `1` turns electron beam ON; `0` blanks beam OFF |

## Walkthrough: drawing a single vector line via VIA + Timer 1 + Shift Register

1. **Set Z-axis intensity:** Write brightness (`+1..+127`) to `ORA` (`$D001`), open CD4052B
   channel 2 (`ORB = $04`, `PB0 = 0`, `SEL = 10`) to sample `z_sh`, then close the mux
   (`ORB = $05`).
2. **Load Y velocity:** Write signed `dy` to `ORA`, open CD4052B channel 0 (`ORB = $00`,
   `SEL = 00`) to sample `y_sh`, and close the mux (`ORB = $01`) so `y_sh` holds while `ORA`
   changes.
3. **Load X velocity and unzero:** Write signed `dx` to `ORA` (wired directly to the X integrator)
   and ensure `PCR` releases `~ZERO` (`CA2 = 1`, e.g. `$CE`).
4. **Unblank and start Timer 1 ramp:** With `ACR = $98` (Timer 1 one-shot `PB7` + SR Mode 6),
   write `$FF` (solid line) or a bitmap byte (raster text) to `SR` (`$D00A`), then write the scale
   factor to `T1L-L` (`$D004`) and `0` to `T1C-H` (`$D005`).
5. **Integration:** Writing `T1C-H` pulls `PB7` (`~RAMP`) LOW. `Via::tick` integrates `(x, y)`
   while `SR` shifts bits onto `CB2` (`~BLANK`) every 2 E-cycles. When `T1C` underflows, `PB7`
   returns HIGH, the `VectorSegment` closes at the exact final coordinate, and `IFR` bit 6 sets.

## Sources and known simplifications

- **Sources:** MOS / Synertek / Rockwell *SY6522 / R6522 VIA Data Sheet* and public GCE Vectrex
  schematic documentation.
- **Simplifications:** Lazy catch-up splits elapsed E-cycle deltas at exact T1, T2, and SR event
  edges, matching single-cycle stepping; unimplemented VIA pins (`CA1`, `CB1` external clock input)
  are not wired to any Vectrex peripheral except the unemulated Light Pen (`CA1`).
