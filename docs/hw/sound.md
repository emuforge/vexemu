# Sound and Controllers (AY-3-8912 and Analog Pots)

## Audio (`crates/vexemu-core/src/audio.rs`)

The Vectrex uses a General Instrument **AY-3-8912** Programmable Sound Generator clocked at
**1.5 MHz**, emulated via emuforge's shared `forge-ym2149` crate (`Ym2149::ay38910()`):

- Three square-wave tone channels (`R0..R5`), 17-bit LFSR noise (`R6`), mixer and I/O port
  direction (`R7`), three 4-bit volume / envelope selects (`R8..R10`), and a 16-step envelope
  generator (`R11..R13`).
- Accessed through VIA Port A (`ORA`/`IRA`) gated by `PB3` (`BC1`) and `PB4` (`BDIR`):
  - `BC1=1, BDIR=1`: latch AY register index (`0..15`) from Port A.
  - `BC1=0, BDIR=1`: write Port A data to latched register.
  - `BC1=1, BDIR=0`: read latched register onto Port A (used to read `R14` buttons).
  - `BC1=0, BDIR=0`: bus inactive.
- **External audio DAC:** CD4052B multiplexer channel 3 (`SEL = 11`, `PB0 = 0`) routes the MC1408
  8-bit bipolar DAC directly to the Vectrex audio amplifier for digitized sound effects and speech.
- **Resampling:** Both sources are mixed and resampled with an exact integer phase accumulator from
  1.5 MHz to **44,100 Hz** stereo (882 stereo frames per 50 Hz video frame) through a deterministic
  fixed-point DC-blocking high-pass filter.

## Controllers (`crates/vexemu-core/src/input.rs`)

- **Buttons:** Eight momentary buttons (Port 1 buttons 1 to 4 on bits 0 to 3, Port 2 buttons 1 to 4
  on bits 4 to 7) are wired active-LOW (`0` = pressed, `1` = released) to AY-3-8912 I/O Port A
  (`R14`).
- **Analog joysticks:** Four potentiometers (`0` = P1 X, `1` = P1 Y, `2` = P2 X, `3` = P2 Y) are
  selected by VIA `(PB2, PB1)` and compared against the signed MC1408 DAC voltage (`ORA as i8`).
  VIA `PB5` reads `1` when the selected potentiometer voltage exceeds the DAC voltage, and `0`
  otherwise.

## Walkthrough: successive-approximation analog joystick read (`Joy_Analog`)

1. The CPU selects an axis on `(PB2, PB1)` (for example `SEL = 00` for Port 1 X) with `PB0 = 1`
   (CD4052B sample-and-hold closed so the CRT is not disturbed).
2. To test the sign/value of the potentiometer, the CPU writes a trial signed threshold to `ORA`
   (starting at `0`, then stepping or bisecting toward `-128..+127`) and reads `IRB` (`$D000`) bit
   5 (`PB5`).
3. `Via::read` compares `input.pot_value(sel)` against `ora as i8` and returns `PB5 = 1` if the
   potentiometer is greater than the DAC value, or `0` otherwise.
4. For `Joy_Digital`, the EXEC tests fixed positive and negative thresholds and writes `+$40`,
   `-$40` (`$C0`), or `0` into `$C81B..$C81E`. In `apps/vexemu`, the `Joystick mode` setting lets
   players choose between full analog axes (`Analog`) or digital cardinal snapping (`Digital`).

## Sources and known simplifications

- **Sources:** General Instrument *AY-3-8910 / AY-3-8912 Data Manual* and public GCE Vectrex
  controller/schematic documentation.
- **Simplifications:** Potentiometer comparator transitions are instantaneous without modeling RC
  settling delay or mechanical center deadzone drift.
