//! MOS 6522 Versatile Interface Adapter (VIA) and Vectrex analog multiplexer interface.
//!
//! Written from the *MOS / Rockwell R6522 VIA Data Sheet* and public GCE Vectrex schematic
//! documentation.
//!
//! ## Vectrex VIA pin wiring
//! - **Port A (`ORA`/`IRA`, `$D001`/`$D00F`):** MC1408 8-bit bipolar DAC (X integrator input and
//!   CD4052B multiplexer input) AND GI AY-3-8912 bidirectional data bus (`DA0–DA7`).
//! - **Port B (`ORB`/`IRB`, `$D000`):**
//!   - `PB0`: `~MUX_EN` (`0` = CD4052B enabled so selected S&H tracks DAC; `1` = hold)
//!   - `PB1`, `PB2`: `SEL0`, `SEL1` (CD4052B channel: `0` = Y S&H, `1` = X/Y offset, `2` = Z
//!     brightness, `3` = external audio DAC; also selects joystick pot `0..3` for comparator)
//!   - `PB3`, `PB4`: AY-3-8912 `BC1` and `BDIR`
//!   - `PB5`: Analog comparator input (`1` if selected joystick pot > DAC, `0` otherwise)
//!   - `PB6`: Cartridge pin 35 (64 KiB bankswitch line)
//!   - `PB7`: `~RAMP` (`0` = integrators deflect, `1` = hold; driven by Timer 1 when `ACR` bit 7 = 1)
//! - **`CA2` (`PCR` bits 3..1):** `~ZERO` (`0` = zero integrators to center, `1` = release)
//! - **`CB2` (`SR` shift-out or `PCR` bits 7..5):** `~BLANK` (`1` = beam ON, `0` = beam BLANKED)
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful};

use crate::audio::Audio;
use crate::input::Input;
use crate::vector::{BeamControl, VectorDisplay};

/// VIA `IFR` / `IER` interrupt flag bit masks.
pub mod irq_bit {
    /// CA2 active edge.
    pub const CA2: u8 = 1 << 0;
    /// CA1 active edge (button / light pen / 3D imager index).
    pub const CA1: u8 = 1 << 1;
    /// Shift register complete (8 bits shifted).
    pub const SR: u8 = 1 << 2;
    /// CB2 active edge.
    pub const CB2: u8 = 1 << 3;
    /// CB1 active edge.
    pub const CB1: u8 = 1 << 4;
    /// Timer 2 timeout.
    pub const T2: u8 = 1 << 5;
    /// Timer 1 timeout.
    pub const T1: u8 = 1 << 6;
    /// Composite IRQ output (`(IFR & IER & 0x7F) != 0`).
    pub const ANY: u8 = 1 << 7;
}

/// MOS 6522 VIA + Vectrex CD4052B analog sample-and-hold latches.
#[derive(Clone, Debug)]
pub struct Via {
    /// Output Register B (`$D000`).
    pub orb: u8,
    /// Output Register A (`$D001` / `$D00F`), directly drives the MC1408 8-bit DAC.
    pub ora: u8,
    /// Data Direction Register B (`$D002`).
    pub ddrb: u8,
    /// Data Direction Register A (`$D003`).
    pub ddra: u8,

    /// Timer 1 16-bit counter (`$D004` lo / `$D005` hi).
    pub t1c: u16,
    /// Timer 1 16-bit latch (`$D006` lo / `$D007` hi).
    pub t1l: u16,
    /// True while Timer 1 is armed to fire `IFR::T1` on underflow.
    t1_active: bool,
    /// Timer 1 `PB7` output level (when `ACR & 0x80 != 0`): `false` = LOW (`~RAMP` active!).
    t1_pb7: bool,

    /// Timer 2 16-bit counter (`$D008` lo / `$D009` hi).
    pub t2c: u16,
    /// Timer 2 low-byte latch.
    pub t2ll: u8,
    /// True while Timer 2 is armed to fire `IFR::T2` on underflow.
    t2_active: bool,

    /// 8-bit Shift Register (`$D00A`).
    pub sr: u8,
    /// Remaining shift pulses in one-shot modes (Modes 5 and 6).
    sr_bits_left: u8,
    /// Down-counter (in E-cycles) to the next shift-register bit transition.
    sr_timer: u16,
    /// Current `CB2` output level produced by the Shift Register.
    sr_cb2: bool,

    /// Auxiliary Control Register (`$D00B`).
    pub acr: u8,
    /// Peripheral Control Register (`$D00C`).
    pub pcr: u8,
    /// Interrupt Flag Register (`$D00D`, bits 0..6; bit 7 is computed).
    pub ifr: u8,
    /// Interrupt Enable Register (`$D00E`, bits 0..6).
    pub ier: u8,

    // ---- CD4052B sample-and-hold analog channels ----
    /// Channel 0: Y-axis integrator velocity (`-128..=+127`).
    pub y_sh: i8,
    /// Channel 1: X/Y integrator offset trim (`-128..=+127`).
    pub offset_sh: i8,
    /// Channel 2: Z-axis beam brightness (`-128..=+127`; `> 0` visible).
    pub z_sh: i8,
    /// Channel 3: External audio DAC level (`-128..=+127`).
    pub audio_sh: i8,
}

impl Default for Via {
    fn default() -> Self {
        Self::new()
    }
}

impl Via {
    /// Construct a freshly reset MOS 6522 VIA.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            orb: 0,
            ora: 0,
            ddrb: 0,
            ddra: 0,
            t1c: 0xFFFF,
            t1l: 0xFFFF,
            t1_active: false,
            t1_pb7: true,
            t2c: 0xFFFF,
            t2ll: 0xFF,
            t2_active: false,
            sr: 0,
            sr_bits_left: 0,
            sr_timer: 0,
            sr_cb2: false,
            acr: 0,
            pcr: 0,
            ifr: 0,
            ier: 0,
            y_sh: 0,
            offset_sh: 0,
            z_sh: 0,
            audio_sh: 0,
        }
    }

    /// Reset all VIA registers and analog sample-and-hold channels to power-on state.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Returns `true` if the VIA is currently asserting the CPU's `IRQ` line.
    #[inline]
    #[must_use]
    pub const fn irq_pending(&self) -> bool {
        (self.ifr & self.ier & 0x7F) != 0
    }

    /// Effective logic level on `PB6` (cartridge pin 35: `true` = high, Bank 0 at power-on).
    #[inline]
    #[must_use]
    pub const fn pb6_high(&self) -> bool {
        if (self.ddrb & 0x40) != 0 { (self.orb & 0x40) != 0 } else { true }
    }

    /// Effective Port B output pins driven onto the Vectrex board (`PB0..PB4`, `PB6`, `PB7`).
    #[inline]
    const fn effective_port_b_out(&self) -> u8 {
        // Unconfigured input bits float high via Vectrex pull-ups.
        let mut pb = (self.orb & self.ddrb) | !self.ddrb;
        if (self.acr & 0x80) != 0 && (self.ddrb & 0x80) != 0 {
            pb = (pb & !0x80) | if self.t1_pb7 { 0x80 } else { 0 };
        }
        pb
    }

    /// Returns `true` if `~ZERO` (`CA2`) is LOW (integrators shorted to center).
    #[inline]
    const fn zero_active(&self) -> bool {
        // PCR bits 3..1: 110 (0x0C) = manual LOW (active), 111 (0x0E) = manual HIGH (inactive).
        // Other modes default to high (inactive) unless explicitly pulsing low.
        ((self.pcr >> 1) & 0x07) == 0b110
    }

    /// Returns `true` if `~RAMP` (`PB7`) is LOW (integrators deflecting).
    #[inline]
    const fn ramp_active(&self) -> bool {
        (self.effective_port_b_out() & 0x80) == 0
    }

    /// Returns `true` if `~BLANK` (`CB2`) is HIGH (electron beam unblanked / ON).
    #[inline]
    const fn beam_unblanked(&self) -> bool {
        let sr_mode = (self.acr >> 2) & 0x07;
        if sr_mode >= 4 {
            // Shift-out modes (4, 5, 6, 7): Shift Register controls CB2 directly.
            self.sr_cb2
        } else {
            // Manual PCR bits 7..5: 111 = HIGH (unblanked), 110 = LOW (blanked).
            ((self.pcr >> 5) & 0x07) == 0b111
        }
    }

    /// Update the CD4052B sample-and-hold channel currently selected by `(PB2, PB1)` if `PB0 == 0`.
    #[inline]
    fn update_analog_mux(&mut self, audio: &mut Audio) {
        let pb = self.effective_port_b_out();
        // PB0 = ~MUX_EN (0 = enabled)
        if (pb & 0x01) == 0 {
            let dac = self.ora as i8;
            match (pb >> 1) & 0x03 {
                0 => self.y_sh = dac,
                1 => self.offset_sh = dac,
                2 => self.z_sh = dac,
                _ => {
                    self.audio_sh = dac;
                    audio.set_dac(dac);
                }
            }
        }
    }

    /// Service the AY-3-8912 PSG bus whenever `BDIR` (`PB4`) or `BC1` (`PB3`) is active.
    #[inline]
    fn update_psg_bus(&mut self, audio: &mut Audio) {
        let pb = self.effective_port_b_out();
        let bc1 = (pb & 0x08) != 0;
        let bdir = (pb & 0x10) != 0;
        match (bdir, bc1) {
            (true, true) => {
                // Latch PSG register address from Port A.
                audio.latch_address(self.ora);
            }
            (true, false) => {
                // Write Port A to latched PSG register.
                audio.write_data(self.ora);
            }
            _ => {}
        }
    }

    /// Read one of the 16 VIA registers (`reg = addr & 0x0F`).
    pub fn read(&mut self, reg: u8, audio: &mut Audio, input: &Input) -> u8 {
        match reg & 0x0F {
            0x0 => {
                // IRB: read Port B (clears CB1/CB2 interrupt flags if configured).
                self.ifr &= !(irq_bit::CB1 | irq_bit::CB2);
                let pb_out = self.effective_port_b_out();
                // PB5 = analog comparator: 1 if selected joystick pot > DAC (signed voltage).
                let sel = (pb_out >> 1) & 0x03;
                let pot = input.pot(sel);
                let dac = self.ora as i8;
                let compare_bit = if pot > dac { 0x20 } else { 0x00 };
                // Output pins read back from ORB (or T1 PB7); input pins read external state.
                let mut val = pb_out & self.ddrb;
                let inputs = (!0x20u8) | compare_bit;
                val |= inputs & !self.ddrb;
                // Even if PB5 were set as output, hardware comparator drives bit 5 when input.
                val
            }
            0x1 => {
                // IRA (with handshake): clears CA1/CA2 flags.
                self.ifr &= !(irq_bit::CA1 | irq_bit::CA2);
                self.read_port_a(audio)
            }
            0x2 => self.ddrb,
            0x3 => self.ddra,
            0x4 => {
                // T1CL: clears T1 interrupt flag.
                self.ifr &= !irq_bit::T1;
                self.t1c as u8
            }
            0x5 => (self.t1c >> 8) as u8,
            0x6 => self.t1l as u8,
            0x7 => (self.t1l >> 8) as u8,
            0x8 => {
                // T2CL: clears T2 interrupt flag.
                self.ifr &= !irq_bit::T2;
                self.t2c as u8
            }
            0x9 => (self.t2c >> 8) as u8,
            0xA => {
                // SR: clears SR interrupt flag.
                self.ifr &= !irq_bit::SR;
                self.sr
            }
            0xB => self.acr,
            0xC => self.pcr,
            0xD => {
                let flags = self.ifr & 0x7F;
                if (flags & self.ier & 0x7F) != 0 { flags | irq_bit::ANY } else { flags }
            }
            0xE => self.ier | 0x80,
            0xF => {
                // IRA (no handshake).
                self.read_port_a(audio)
            }
            _ => unreachable!(),
        }
    }

    #[inline]
    fn read_port_a(&self, audio: &Audio) -> u8 {
        let pb = self.effective_port_b_out();
        let bc1 = (pb & 0x08) != 0;
        let bdir = (pb & 0x10) != 0;
        let ext = if !bdir && bc1 { audio.read_data() } else { 0xFF };
        (self.ora & self.ddra) | (ext & !self.ddra)
    }

    /// Returns `true` if writing `val` to VIA register `reg` will interact with the AY-3-8912 PSG
    /// bus (`BDIR=1`) or the CD4052B channel-3 audio DAC (`PB0=0, SEL=3`), requiring audio catch-up.
    #[inline]
    #[must_use]
    pub const fn write_touches_audio(&self, reg: u8, val: u8) -> bool {
        let (orb, ddrb) = match reg & 0x0F {
            0x0 => (val, self.ddrb),
            0x2 => (self.orb, val),
            0x1 | 0x3 | 0xF => (self.orb, self.ddrb),
            _ => return false,
        };
        let mut pb = (orb & ddrb) | !ddrb;
        if (self.acr & 0x80) != 0 && (ddrb & 0x80) != 0 {
            pb = (pb & !0x80) | if self.t1_pb7 { 0x80 } else { 0 };
        }
        // PSG write/latch (BDIR = PB4) or CD4052B audio DAC channel 3 (PB0=0, PB2..1=11).
        (pb & 0x10) != 0 || (pb & 0x07) == 0x06
    }

    /// Write one of the 16 VIA registers (`reg = addr & 0x0F`).
    pub fn write(&mut self, reg: u8, val: u8, vector: &mut VectorDisplay, audio: &mut Audio) {
        match reg & 0x0F {
            0x0 => {
                self.orb = val;
                self.ifr &= !(irq_bit::CB1 | irq_bit::CB2);
                self.update_analog_mux(audio);
                self.update_psg_bus(audio);
            }
            0x1 => {
                self.ora = val;
                self.ifr &= !(irq_bit::CA1 | irq_bit::CA2);
                self.update_analog_mux(audio);
                self.update_psg_bus(audio);
            }
            0x2 => {
                self.ddrb = val;
                self.update_analog_mux(audio);
                self.update_psg_bus(audio);
            }
            0x3 => {
                self.ddra = val;
                self.update_analog_mux(audio);
            }
            0x4 | 0x6 => {
                // T1CL / T1LL write updates low latch.
                self.t1l = (self.t1l & 0xFF00) | u16::from(val);
            }
            0x5 => {
                // T1CH write loads T1L hi, transfers latch to counter, clears IFR::T1, arms T1,
                // and pulls PB7 LOW (`~RAMP` active) when ACR bit 7 is set.
                self.t1l = (self.t1l & 0x00FF) | (u16::from(val) << 8);
                self.t1c = self.t1l;
                self.ifr &= !irq_bit::T1;
                self.t1_active = true;
                if (self.acr & 0x80) != 0 {
                    self.t1_pb7 = false;
                }
            }
            0x7 => {
                // T1LH write updates high latch and clears IFR::T1.
                self.t1l = (self.t1l & 0x00FF) | (u16::from(val) << 8);
                self.ifr &= !irq_bit::T1;
            }
            0x8 => {
                self.t2ll = val;
            }
            0x9 => {
                // T2CH write loads T2C from (val, T2LL), clears IFR::T2, arms one-shot T2.
                self.t2c = (u16::from(val) << 8) | u16::from(self.t2ll);
                self.ifr &= !irq_bit::T2;
                self.t2_active = true;
            }
            0xA => {
                self.sr = val;
                self.ifr &= !irq_bit::SR;
                self.start_shift_register();
            }
            0xB => {
                let prev_sr_mode = (self.acr >> 2) & 0x07;
                self.acr = val;
                let new_sr_mode = (self.acr >> 2) & 0x07;
                if new_sr_mode == 0 {
                    self.sr_bits_left = 0;
                } else if new_sr_mode != prev_sr_mode && new_sr_mode >= 4 {
                    self.start_shift_register();
                }
            }
            0xC => {
                self.pcr = val;
                if self.zero_active() {
                    vector.zero_integrators();
                }
            }
            0xD => {
                // Writing 1 bits clears corresponding IFR flags.
                self.ifr &= !(val & 0x7F);
            }
            0xE => {
                if (val & 0x80) != 0 {
                    self.ier |= val & 0x7F;
                } else {
                    self.ier &= !(val & 0x7F);
                }
            }
            0xF => {
                // ORA without handshake.
                self.ora = val;
                self.update_analog_mux(audio);
                self.update_psg_bus(audio);
            }
            _ => unreachable!(),
        }
    }

    fn start_shift_register(&mut self) {
        let mode = (self.acr >> 2) & 0x07;
        match mode {
            // Mode 4: Free-running shift out at T2 rate.
            4 => {
                self.sr_cb2 = (self.sr & 0x80) != 0;
                self.sr = self.sr.rotate_left(1);
                self.sr_bits_left = 8;
                self.sr_timer = (u16::from(self.t2ll) + 2).saturating_mul(2);
            }
            // Mode 5: One-shot 8-bit shift out at T2 rate.
            5 => {
                self.sr_cb2 = (self.sr & 0x80) != 0;
                self.sr = self.sr.rotate_left(1);
                self.sr_bits_left = 7;
                self.sr_timer = (u16::from(self.t2ll) + 2).saturating_mul(2);
            }
            // Mode 6: One-shot 8-bit shift out under Phi2 (2 E-cycles per bit = 16 cycles/byte).
            6 => {
                self.sr_cb2 = (self.sr & 0x80) != 0;
                self.sr = self.sr.rotate_left(1);
                self.sr_bits_left = 7;
                self.sr_timer = 2;
            }
            _ => {
                self.sr_bits_left = 0;
                self.sr_timer = 0;
            }
        }
    }

    /// Estimate the minimum number of E-cycles until an enabled VIA interrupt can fire.
    ///
    /// Never returns a value larger than the actual next interrupt time (may be smaller).
    #[inline]
    #[must_use]
    pub fn cycles_until_next_irq(&self) -> u32 {
        let enabled = self.ier & 0x7F;
        if enabled == 0 {
            return u32::MAX;
        }
        if (self.ifr & enabled) != 0 {
            return 0;
        }
        let mut min_c = u32::MAX;
        if (enabled & irq_bit::T1) != 0 && self.t1_active {
            min_c = min_c.min(u32::from(self.t1c) + 1);
        }
        if (enabled & irq_bit::T2) != 0 && self.t2_active {
            min_c = min_c.min(u32::from(self.t2c) + 1);
        }
        if (enabled & irq_bit::SR) != 0 && self.sr_bits_left > 0 {
            min_c = min_c.min(u32::from(self.sr_timer).max(1));
        }
        min_c
    }

    /// Advance VIA timers, Shift Register, and analog vector beam by `cycles` E-clocks.
    ///
    /// Splits `cycles` at exact T1, T2, and Shift Register event boundaries so vector endpoints
    /// and rasterized text dots remain cycle-exact while long silent/steady spans run in O(1).
    /// Audio is synchronized independently when PSG/DAC registers are written or at frame end.
    #[inline(always)]
    pub fn tick(&mut self, cycles: u32, vector: &mut VectorDisplay) {
        if cycles == 0 {
            return;
        }

        let sr_mode = (self.acr >> 2) & 0x07;
        let sr_running = (sr_mode == 4 || sr_mode == 5 || sr_mode == 6) && self.sr_timer > 0;

        // Fast path: no timer underflow and no active shift-register clock during `cycles`.
        if !sr_running && cycles <= u32::from(self.t1c) && cycles <= u32::from(self.t2c) {
            let zero = self.zero_active();
            let ramp = self.ramp_active();
            let unblanked = self.beam_unblanked();
            if zero || ramp || (unblanked && self.z_sh > 0) {
                vector.step_beam(
                    cycles,
                    BeamControl {
                        zero_active: zero,
                        ramp_active: ramp,
                        unblanked,
                        dx: i32::from(self.ora as i8) + i32::from(self.offset_sh),
                        dy: i32::from(self.y_sh) + i32::from(self.offset_sh),
                        z: self.z_sh,
                    },
                );
            }
            self.t1c -= cycles as u16;
            self.t2c -= cycles as u16;
            return;
        }

        self.tick_events(cycles, sr_mode, vector);
    }

    #[inline(never)]
    fn tick_events(&mut self, mut cycles: u32, sr_mode: u8, vector: &mut VectorDisplay) {
        let zero = self.zero_active();
        let dx = i32::from(self.ora as i8) + i32::from(self.offset_sh);
        let dy = i32::from(self.y_sh) + i32::from(self.offset_sh);
        let z = self.z_sh;

        while cycles > 0 {
            let mut step = cycles;

            // Next Timer 1 underflow (when t1c transitions 0 -> 0xFFFF).
            let to_t1 = u32::from(self.t1c) + 1;
            step = step.min(to_t1);

            // Next Timer 2 underflow.
            let to_t2 = u32::from(self.t2c) + 1;
            step = step.min(to_t2);

            // Next Shift Register bit edge (if actively shifting).
            let sr_running = (sr_mode == 4 || sr_mode == 5 || sr_mode == 6) && self.sr_timer > 0;
            if sr_running {
                step = step.min(u32::from(self.sr_timer));
            }

            // Integrate CRT electron beam over this constant-state sub-interval.
            vector.step_beam(
                step,
                BeamControl {
                    zero_active: zero,
                    ramp_active: self.ramp_active(),
                    unblanked: self.beam_unblanked(),
                    dx,
                    dy,
                    z,
                },
            );

            // Advance Timer 1.
            if step == to_t1 {
                if self.t1_active {
                    self.ifr |= irq_bit::T1;
                    if (self.acr & 0x40) != 0 {
                        // Free-run mode: reload from latch and toggle PB7.
                        self.t1c = self.t1l;
                        if (self.acr & 0x80) != 0 {
                            self.t1_pb7 = !self.t1_pb7;
                        }
                    } else {
                        // One-shot mode: PB7 returns HIGH (`~RAMP` inactive), counter rolls over.
                        self.t1c = 0xFFFF;
                        self.t1_active = false;
                        if (self.acr & 0x80) != 0 {
                            self.t1_pb7 = true;
                        }
                    }
                } else {
                    self.t1c = 0xFFFF;
                }
            } else {
                self.t1c -= step as u16;
            }

            // Advance Timer 2.
            if step == to_t2 {
                if self.t2_active {
                    self.ifr |= irq_bit::T2;
                    self.t2_active = false;
                }
                self.t2c = 0xFFFF;
            } else {
                self.t2c -= step as u16;
            }

            // Advance Shift Register.
            if sr_running {
                self.sr_timer -= step as u16;
                if self.sr_timer == 0 {
                    match sr_mode {
                        4 => {
                            // Free-running at T2 rate.
                            self.sr_cb2 = (self.sr & 0x80) != 0;
                            self.sr = self.sr.rotate_left(1);
                            self.sr_timer = (u16::from(self.t2ll) + 2).saturating_mul(2);
                        }
                        5 | 6 => {
                            if self.sr_bits_left > 0 {
                                self.sr_cb2 = (self.sr & 0x80) != 0;
                                self.sr = self.sr.rotate_left(1);
                                self.sr_bits_left -= 1;
                                self.sr_timer = if sr_mode == 6 {
                                    2
                                } else {
                                    (u16::from(self.t2ll) + 2).saturating_mul(2)
                                };
                            } else {
                                // All 8 bits finished shifting out: assert IFR::SR and hold CB2.
                                self.ifr |= irq_bit::SR;
                            }
                        }
                        _ => {}
                    }
                }
            }

            cycles -= step;
        }
    }
}

impl Stateful for Via {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"VIA6", 1, |io, _| {
            self.orb.state(io);
            self.ora.state(io);
            self.ddrb.state(io);
            self.ddra.state(io);
            self.t1c.state(io);
            self.t1l.state(io);
            self.t1_active.state(io);
            self.t1_pb7.state(io);
            self.t2c.state(io);
            self.t2ll.state(io);
            self.t2_active.state(io);
            self.sr.state(io);
            self.sr_bits_left.state(io);
            self.sr_timer.state(io);
            self.sr_cb2.state(io);
            self.acr.state(io);
            self.pcr.state(io);
            self.ifr.state(io);
            self.ier.state(io);
            self.y_sh.state(io);
            self.offset_sh.state(io);
            self.z_sh.state(io);
            self.audio_sh.state(io);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Controller;

    #[test]
    fn timer1_oneshot_drives_pb7_ramp_and_stops_vector_at_exact_length() {
        let mut via = Via::new();
        let mut vector = VectorDisplay::new();
        let mut audio = Audio::new();

        // Configure Port A & B outputs, ACR = T1 PB7 one-shot + SR Mode 6 ($98), PCR = $CE (unzero)
        via.write(0x2, 0xDF, &mut vector, &mut audio); // DDRB (PB5 input)
        via.write(0x3, 0xFF, &mut vector, &mut audio); // DDRA
        via.write(0xB, 0x98, &mut vector, &mut audio); // ACR
        via.write(0xC, 0xCE, &mut vector, &mut audio); // PCR (CA2=1 unzero)

        // Set Z brightness = +100 via MUX channel 2
        via.write(0x1, 100, &mut vector, &mut audio);
        via.write(0x0, 0x04, &mut vector, &mut audio); // PB0=0, SEL=10 (Z)
        via.write(0x0, 0x05, &mut vector, &mut audio); // MUX hold

        // Set Y velocity = +50 via MUX channel 0
        via.write(0x1, 50, &mut vector, &mut audio);
        via.write(0x0, 0x00, &mut vector, &mut audio); // PB0=0, SEL=00 (Y)
        via.write(0x0, 0x01, &mut vector, &mut audio); // MUX hold

        // Set X velocity = +80 on DAC, unblank with SR=$FF, start T1 for 99 (+1 = 100 cycles)
        via.write(0x1, 80, &mut vector, &mut audio);
        via.write(0xA, 0xFF, &mut vector, &mut audio);
        via.write(0x4, 99, &mut vector, &mut audio);
        via.write(0x5, 0, &mut vector, &mut audio); // starts T1, pulls PB7=0 (~RAMP active!)

        // Tick 200 cycles: beam MUST integrate only for 100 cycles then stop when T1 expires!
        via.tick(200, &mut vector);
        assert_eq!((vector.x, vector.y), (80 * 100, 50 * 100));
        assert_ne!(via.ifr & irq_bit::T1, 0);
        assert!(!via.ramp_active());
    }

    #[test]
    fn shift_register_mode6_emits_raster_pattern_every_two_cycles() {
        let mut via = Via::new();
        let mut vector = VectorDisplay::new();
        let mut audio = Audio::new();

        via.write(0x2, 0xDF, &mut vector, &mut audio);
        via.write(0x3, 0xFF, &mut vector, &mut audio);
        via.write(0xB, 0x98, &mut vector, &mut audio); // SR Mode 6
        via.write(0xC, 0xCE, &mut vector, &mut audio);

        // Z = 100, Y = 0, X = 100
        via.write(0x1, 100, &mut vector, &mut audio);
        via.write(0x0, 0x04, &mut vector, &mut audio);
        via.write(0x0, 0x01, &mut vector, &mut audio);

        // Start T1 for 40 cycles, write alternating pattern 0b1010_1010 ($AA) to SR
        via.write(0x4, 40, &mut vector, &mut audio);
        via.write(0x5, 0, &mut vector, &mut audio);
        via.write(0xA, 0xAA, &mut vector, &mut audio);
        via.tick(20, &mut vector);

        // 4 lit bits in 0xAA -> 4 distinct unblanked segments of 2 cycles each!
        assert_eq!(vector.segments().len(), 4);
        assert_ne!(via.ifr & irq_bit::SR, 0);
    }

    #[test]
    fn joystick_analog_comparator_compares_selected_pot_against_dac() {
        let mut via = Via::new();
        let mut vector = VectorDisplay::new();
        let mut audio = Audio::new();
        let input =
            Input { ports: [Controller { x: 40, y: -60, buttons: 0 }, Controller::default()] };

        via.write(0x2, 0xDF, &mut vector, &mut audio); // PB5 input
        via.write(0x3, 0xFF, &mut vector, &mut audio);

        // Select P1 X (SEL=00), MUX disabled (PB0=1)
        via.write(0x0, 0x01, &mut vector, &mut audio);
        via.write(0x1, 30, &mut vector, &mut audio); // DAC = +30 < pot (+40) -> PB5 = 1
        assert_ne!(via.read(0x0, &mut audio, &input) & 0x20, 0);
        via.write(0x1, 50, &mut vector, &mut audio); // DAC = +50 > pot (+40) -> PB5 = 0
        assert_eq!(via.read(0x0, &mut audio, &input) & 0x20, 0);

        // Select P1 Y (SEL=01 -> PB1=1), pot = -60
        via.write(0x0, 0x03, &mut vector, &mut audio);
        via.write(0x1, (-70i8) as u8, &mut vector, &mut audio); // DAC = -70 < pot (-60) -> PB5 = 1
        assert_ne!(via.read(0x0, &mut audio, &input) & 0x20, 0);
        via.write(0x1, (-50i8) as u8, &mut vector, &mut audio); // DAC = -50 > pot (-60) -> PB5 = 0
        assert_eq!(via.read(0x0, &mut audio, &input) & 0x20, 0);
    }
}
