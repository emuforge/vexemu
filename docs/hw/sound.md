# Sound and Controllers (AY-3-8912 and Analog Pots)

## Audio (`crates/vexemu-core/src/audio.rs`)

The Vectrex uses a General Instrument **AY-3-8912** Programmable Sound Generator clocked at
**1.5 MHz**, emulated via emuforge's shared `forge-ym2149` crate (`Ym2149::ay38910()`):

- Three square-wave tone channels (`R0–R5`), 17-bit LFSR noise (`R6`), mixer and port direction
  (`R7`), three 4-bit volume / envelope selects (`R8–R10`), and a 16-step envelope generator
  (`R11–R13`).
- Accessed through VIA Port A (`ORA`/`IRA`) gated by `PB3` (`BC1`) and `PB4` (`BDIR`).
- **External audio DAC:** CD4052B multiplexer channel 3 routes the MC1408 8-bit DAC directly to
  the Vectrex audio amplifier for digitized effects and speech (such as *Spike*).
- **Resampling:** Both sources are mixed and resampled with an exact integer phase accumulator from
  1.5 MHz to **44,100 Hz** stereo (882 stereo frames per 50 Hz video frame) through a deterministic
  fixed-point DC-blocking high-pass filter.

## Controllers (`crates/vexemu-core/src/input.rs`)

- **Buttons:** Eight momentary buttons (Port 1 buttons 1–4 on bits 0–3, Port 2 buttons 1–4 on bits
  4–7) are wired active-LOW (`0` = pressed, `1` = released) to AY-3-8912 I/O Port A (`R14`).
- **Analog joysticks:** Four potentiometers (P1 X, P1 Y, P2 X, P2 Y) are selected by VIA
  `(PB2, PB1)` and compared against the signed MC1408 DAC voltage (`ORA as i8`). VIA `PB5` reads
  `1` when the selected potentiometer voltage exceeds the DAC voltage, and `0` otherwise.
