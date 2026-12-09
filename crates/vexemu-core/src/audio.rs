//! Vectrex sound subsystem: GI AY-3-8912 PSG (via `forge-ym2149`) plus external CD4052B audio DAC.
//!
//! The AY-3-8912 is clocked at the Vectrex 1.5 MHz E-clock and handles three tone channels,
//! 17-bit LFSR noise, a 16-step envelope generator, and 8-bit I/O Port A (controller buttons).
//! Channel 3 of the CD4052B analog multiplexer routes the MC1408 8-bit DAC directly to the
//! audio amplifier for digitized sound effects and speech (e.g., *Spike*).
#![forbid(unsafe_code)]

use forge_state::{StateIo, Stateful};
use forge_ym2149::Ym2149;

/// Vectrex CPU / PSG master E-clock frequency in Hz (6 MHz crystal / 4).
pub const CPU_CLOCK: u32 = 1_500_000;

/// Host audio output sample rate in Hz (exact integer 882 stereo frames per 50 Hz video frame).
pub const AUDIO_RATE: u32 = 44_100;

/// Audio synthesizer combining the AY-3-8912 PSG and the external analog audio DAC.
#[derive(Clone, Debug)]
pub struct Audio {
    psg: Ym2149,
    /// Latched AY-3-8912 register address (`0..=15`).
    latched_reg: u8,
    /// External audio DAC level from CD4052B channel 3 (`-128..=+127`).
    dac_level: i8,
    /// Integer phase accumulator for exact `CPU_CLOCK -> AUDIO_RATE` resampling.
    sample_acc: u32,
    /// First-order high-pass DC-blocker state (Q16 fixed-point for cross-platform determinism).
    dc_prev_in: i32,
    dc_prev_out: i32,
    /// Interleaved stereo `i16` samples generated during the current frame.
    samples: Vec<i16>,
}

impl Default for Audio {
    fn default() -> Self {
        Self::new()
    }
}

impl Audio {
    /// Create a newly reset Vectrex audio subsystem.
    #[must_use]
    pub fn new() -> Self {
        Self {
            psg: Ym2149::ay38910(),
            latched_reg: 0,
            dac_level: 0,
            sample_acc: 0,
            dc_prev_in: 0,
            dc_prev_out: 0,
            samples: Vec::with_capacity(2048),
        }
    }

    /// Reset PSG registers, DAC level, and filter state.
    pub fn reset(&mut self) {
        self.psg = Ym2149::ay38910();
        self.latched_reg = 0;
        self.dac_level = 0;
        self.sample_acc = 0;
        self.dc_prev_in = 0;
        self.dc_prev_out = 0;
        self.samples.clear();
    }

    /// Clear the per-frame stereo sample buffer before running a new frame.
    pub fn begin_frame(&mut self) {
        self.samples.clear();
    }

    /// Interleaved stereo `i16` samples generated during the last frame.
    #[must_use]
    pub fn samples(&self) -> &[i16] {
        &self.samples
    }

    /// Update external controller button pins on AY-3-8912 I/O Port A (active LOW).
    #[inline]
    pub fn set_port_a(&mut self, port_a: u8) {
        self.psg.set_port_a(port_a);
    }

    /// Latch a PSG register index (`0..=15`) when `BDIR=1, BC1=1`.
    #[inline]
    pub fn latch_address(&mut self, val: u8) {
        self.latched_reg = val & 0x0F;
    }

    /// Write `val` to the currently latched PSG register when `BDIR=1, BC1=0`.
    #[inline]
    pub fn write_data(&mut self, val: u8) {
        self.psg.write(self.latched_reg, val);
    }

    /// Read the currently latched PSG register when `BDIR=0, BC1=1`.
    #[inline]
    #[must_use]
    pub fn read_data(&self) -> u8 {
        self.psg.read(self.latched_reg)
    }

    /// Update the external CD4052B channel-3 audio DAC sample (`-128..=+127`).
    #[inline]
    pub fn set_dac(&mut self, level: i8) {
        self.dac_level = level;
    }

    /// Read a PSG register directly (for debugging/firmware boundary inspection).
    #[must_use]
    pub fn psg_reg(&self, reg: u8) -> u8 {
        self.psg.read(reg)
    }

    /// Advance the PSG by `cycles` E-clock ticks and emit resampled stereo `i16` samples.
    pub fn tick(&mut self, mut cycles: u32) {
        while cycles > 0 {
            // Compute how many CPU cycles until the next 44.1 kHz sample point.
            let needed = (CPU_CLOCK - self.sample_acc).div_ceil(AUDIO_RATE);
            let step = cycles.min(needed);
            self.psg.clock_many(step);
            cycles -= step;
            self.sample_acc += step * AUDIO_RATE;

            while self.sample_acc >= CPU_CLOCK {
                self.sample_acc -= CPU_CLOCK;
                let sample = self.mix_sample();
                self.samples.push(sample);
                self.samples.push(sample);
            }
        }
    }

    #[inline]
    fn mix_sample(&mut self) -> i16 {
        // `psg.output()` is in 0.0..=3.0 (3 channels, each 0.0..=1.0).
        // Scale to signed 16-bit headroom (~7000 per channel) plus external DAC speech.
        let psg_i = (self.psg.output() * 6800.0) as i32;
        let dac_i = i32::from(self.dac_level) * 96;
        let raw = psg_i + dac_i;

        // Deterministic fixed-point first-order DC blocker (R ≈ 0.996):
        // y[n] = x[n] - x[n-1] + (255/256) * y[n-1]
        let y = raw - self.dc_prev_in + ((self.dc_prev_out * 255) >> 8);
        self.dc_prev_in = raw;
        self.dc_prev_out = y;

        y.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }
}

impl Stateful for Audio {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"AUDI", 1, |io, _| {
            self.psg.state(io);
            self.latched_reg.state(io);
            self.dac_level.state(io);
            self.sample_acc.state(io);
            self.dc_prev_in.state(io);
            self.dc_prev_out.state(io);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_50hz_frame_emits_exact_882_stereo_audio_frames() {
        let mut audio = Audio::new();
        audio.begin_frame();
        audio.tick(30_000);
        assert_eq!(audio.samples().len(), 882 * 2);
    }

    #[test]
    fn ay38912_port_a_returns_active_low_buttons() {
        let mut audio = Audio::new();
        audio.set_port_a(0b1111_0111); // P1 button 4 pressed
        audio.latch_address(14);
        assert_eq!(audio.read_data(), 0b1111_0111);
    }
}
