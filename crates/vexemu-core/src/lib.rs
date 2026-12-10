//! GCE Vectrex emulator core (`vexemu-core`).
//!
//! Pure, deterministic, stepped core with no windowing, sound device, gamepad, thread, or
//! front-end dependencies. Drives a Motorola MC68A09 CPU ([`vex_m6809::Cpu`]), MOS 6522 VIA
//! ([`via::Via`]), analog CRT vector generator and P4 phosphor rasterizer
//! ([`vector::VectorDisplay`]), and GI AY-3-8912 PSG + external DAC ([`audio::Audio`]).
#![forbid(unsafe_code)]

pub mod audio;
pub mod cartridge;
pub mod exec;
pub mod input;
pub mod vector;
pub mod via;

use forge_state::{StateIo, Stateful};
use vex_m6809::{Bus, Cpu};

pub use audio::{AUDIO_RATE, Audio, CPU_CLOCK};
pub use cartridge::{Cartridge, CartridgeError, Mapping};
pub use input::{Controller, Input};
pub use vector::{HEIGHT, VectorDisplay, VectorSegment, WIDTH};
pub use via::Via;

/// Nominal Vectrex refresh rate in Hz (1.5 MHz / 30,000 E-cycles = 50.0 Hz).
pub const FRAME_RATE: f64 = 50.0;

/// E-clock cycles per nominal 50 Hz frame (`1,500,000 / 50 = 30,000`).
pub const CYCLES_PER_FRAME: u32 = CPU_CLOCK / 50;

/// Size of Vectrex system RAM (`$C800–$CBFF`, mirrored across `$C800–$CFFF`).
pub const RAM_SIZE: usize = 1024;

/// Size of the Vectrex EXEC ROM (`$E000–$FFFF`).
pub const EXEC_SIZE: usize = 8192;

/// Power-on settings for constructing a [`Console`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Initial fill byte for the 1 KiB system RAM at power-on (deterministic default: `0x00`).
    pub ram_fill: u8,
}

/// Complete GCE Vectrex console state.
#[derive(Clone, Debug)]
pub struct Console {
    /// Motorola MC68A09 microprocessor.
    pub cpu: Cpu,
    /// MOS 6522 VIA and CD4052B analog sample-and-hold latches.
    pub via: Via,
    /// Analog CRT deflection integrators and P4 phosphor framebuffer.
    pub vector: VectorDisplay,
    /// GI AY-3-8912 PSG and external audio DAC synthesizer.
    pub audio: Audio,
    /// 1 KiB system RAM (`$C800–$CBFF`, mirrored at `$CC00–$CFFF`).
    pub ram: [u8; RAM_SIZE],
    /// 8 KiB EXEC ROM (`$E000–$FFFF`), either our built-in replacement or a developer dump.
    exec_rom: Box<[u8; EXEC_SIZE]>,
    /// True if an external developer EXEC ROM has been installed (never in published builds).
    external_exec: bool,
    /// Loaded cartridge ROM (`$0000–$7FFF`).
    cartridge: Cartridge,
    /// Current controller inputs for Ports 1 and 2.
    input: Input,
    /// Total E-clock cycles executed since reset.
    cycle: u64,
    /// E-clock cycle up to which VIA and vector have been synchronized.
    synced_cycle: u64,
    /// E-clock cycle up to which AY-3-8912 audio + DAC have been synchronized (lazy catch-up).
    audio_synced_cycle: u64,
    /// Next cycle at which VIA could possibly assert `IRQ` (lazy check).
    next_irq_cycle: u64,
    /// Power-on settings.
    settings: Settings,
    /// Optional record of addresses read as data from `$E000–$FFFF` (when `record_exec_reads` is
    /// set by `vexemu-dev --features firmware` for `forge-firmware` boundary masking).
    exec_data_reads: Vec<u32>,
    /// True only while `vexemu-dev --features firmware` is recording ROM data reads.
    record_exec_reads: bool,
}

impl Console {
    /// Construct a Vectrex console from raw cartridge bytes.
    ///
    /// # Errors
    /// Returns [`CartridgeError`] if the ROM image is empty or exceeds 64 KiB.
    pub fn from_bytes(bytes: &[u8], settings: Settings) -> Result<Self, CartridgeError> {
        let cartridge = Cartridge::load(bytes)?;
        Ok(Self::from_cartridge(cartridge, settings))
    }

    /// Construct a Vectrex console from an already-loaded [`Cartridge`].
    #[must_use]
    pub fn from_cartridge(cartridge: Cartridge, settings: Settings) -> Self {
        let mut console = Self {
            cpu: Cpu::new(),
            via: Via::new(),
            vector: VectorDisplay::new(),
            audio: Audio::new(),
            ram: [settings.ram_fill; RAM_SIZE],
            exec_rom: exec::build_exec_rom(),
            external_exec: false,
            cartridge,
            input: Input::default(),
            cycle: 0,
            synced_cycle: 0,
            audio_synced_cycle: 0,
            next_irq_cycle: u64::MAX,
            settings,
            exec_data_reads: Vec::new(),
            record_exec_reads: false,
        };
        console.reset();
        console
    }

    /// Install an external 8 KiB EXEC ROM dump for developer-only boundary comparison
    /// (`vexemu-dev --features firmware`). Resets the console immediately.
    pub fn install_external_exec(&mut self, rom: Box<[u8; EXEC_SIZE]>) {
        self.exec_rom = rom;
        self.external_exec = true;
        self.reset();
    }

    /// Switch from an external developer EXEC ROM to our built-in replacement in place without
    /// resetting CPU, RAM, or peripheral state (used by `forge-firmware` call-by-call comparison).
    pub fn switch_to_builtin_exec(&mut self) {
        self.exec_rom = exec::build_exec_rom();
        self.external_exec = false;
    }

    /// Enable or disable recording of data reads from `$E000–$FFFF` (for `forge-firmware`).
    pub fn set_record_exec_reads(&mut self, enable: bool) {
        self.record_exec_reads = enable;
        self.exec_data_reads.clear();
    }

    /// Drain recorded data-read addresses from `$E000–$FFFF` since the last drain.
    pub fn take_exec_data_reads(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.exec_data_reads)
    }

    /// Read one byte from the currently installed EXEC ROM (`addr` in `$E000..=$FFFF`), for
    /// `forge-firmware` internal masking (never printed or logged).
    #[must_use]
    pub fn exec_rom_byte(&self, addr: u16) -> u8 {
        if addr >= 0xE000 { self.exec_rom[usize::from(addr - 0xE000)] } else { 0xFF }
    }

    /// Returns `true` if an external developer EXEC ROM is active.
    #[must_use]
    pub const fn has_external_exec(&self) -> bool {
        self.external_exec
    }

    /// Returns a reference to the loaded [`Cartridge`].
    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    /// Returns the active [`Settings`].
    #[must_use]
    pub const fn settings(&self) -> Settings {
        self.settings
    }

    /// Total E-clock cycles executed since reset.
    #[must_use]
    pub const fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Read a byte from the 64 KiB address space without side effects (for tests & dev tools).
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF => self.cartridge.read(addr, self.via.pb6_high()),
            0xC800..=0xCFFF => self.ram[usize::from(addr & 0x03FF)],
            0xE000..=0xFFFF => self.exec_rom[usize::from(addr - 0xE000)],
            _ => 0xFF,
        }
    }

    /// Reset the console to power-on state (preserves the loaded cartridge and EXEC ROM).
    pub fn reset(&mut self) {
        self.via.reset();
        self.vector.reset();
        self.audio.reset();
        self.ram.fill(self.settings.ram_fill);
        self.cycle = 0;
        self.synced_cycle = 0;
        self.audio_synced_cycle = 0;
        self.next_irq_cycle = u64::MAX;
        self.audio.set_port_a(self.input.port_a_buttons());

        self.cpu = Cpu::new();
        {
            let mut bus = SystemBus {
                via: &mut self.via,
                vector: &mut self.vector,
                audio: &mut self.audio,
                ram: &mut self.ram,
                exec_rom: &self.exec_rom,
                cartridge: &self.cartridge,
                input: &self.input,
                cycle: &mut self.cycle,
                synced_cycle: &mut self.synced_cycle,
                audio_synced_cycle: &mut self.audio_synced_cycle,
                next_irq_cycle: &mut self.next_irq_cycle,
                record_exec_reads: self.record_exec_reads,
                exec_data_reads: &mut self.exec_data_reads,
            };
            self.cpu.reset(&mut bus);
        }
        self.cycle = 0;
        self.synced_cycle = 0;
        self.audio_synced_cycle = 0;
    }

    /// Step a single MC6809 instruction (or built-in EXEC routine) and return E-cycles consumed.
    #[inline]
    pub fn step_instruction(&mut self) -> u32 {
        // Only catch up VIA/IRQ before the instruction if we have reached `next_irq_cycle`.
        if self.cycle >= self.next_irq_cycle {
            self.sync_peripherals();
            self.cpu.set_irq(self.via.irq_pending());
        }

        if !self.external_exec
            && self.cpu.pc >= 0xE000
            && let Some(cycles) = exec::try_exec_trap(self)
        {
            return cycles;
        }

        let mut bus = SystemBus {
            via: &mut self.via,
            vector: &mut self.vector,
            audio: &mut self.audio,
            ram: &mut self.ram,
            exec_rom: &self.exec_rom,
            cartridge: &self.cartridge,
            input: &self.input,
            cycle: &mut self.cycle,
            synced_cycle: &mut self.synced_cycle,
            audio_synced_cycle: &mut self.audio_synced_cycle,
            next_irq_cycle: &mut self.next_irq_cycle,
            record_exec_reads: self.record_exec_reads,
            exec_data_reads: &mut self.exec_data_reads,
        };
        self.cpu.step(&mut bus)
    }

    /// Prepare audio and vector buffers for instruction-stepped frame execution (used by dev tools).
    pub fn begin_frame_step(&mut self, input: Input) -> u64 {
        self.input = input;
        self.audio.set_port_a(input.port_a_buttons());
        self.audio.begin_frame();
        self.vector.begin_frame();
        self.cycle + u64::from(CYCLES_PER_FRAME)
    }

    /// Finalize an instruction-stepped frame, catching up peripherals, audio, and rasterizing vectors.
    pub fn finish_frame_step(&mut self) {
        self.sync_peripherals();
        self.sync_audio();
        self.cpu.set_irq(self.via.irq_pending());
        self.vector.finish_frame();
    }

    /// Run one nominal 50 Hz frame (30,000 E-clock cycles), updating audio and framebuffer.
    pub fn run_frame(&mut self, input: Input) {
        self.run_frame_with_raster(input, true);
    }

    /// Run one nominal 50 Hz frame (30,000 E-clock cycles), optionally skipping CPU pixel
    /// rasterization when an external renderer (such as a GPU vector extra) consumes
    /// [`Console::vector_segments`] directly.
    pub fn run_frame_with_raster(&mut self, input: Input, rasterize: bool) {
        let target = self.begin_frame_step(input);
        while self.cycle < target {
            self.step_instruction();
        }
        self.sync_peripherals();
        self.sync_audio();
        self.cpu.set_irq(self.via.irq_pending());
        if rasterize {
            self.vector.finish_frame();
        }
    }

    /// Resolution-independent CRT beam segments emitted during the last frame in hardware
    /// integrator coordinates (`±vector::MAX_COORD`), for GPU or vector display extras.
    #[must_use]
    pub fn vector_segments(&self) -> &[VectorSegment] {
        self.vector.segments()
    }

    /// Catch up VIA timers, Shift Register, and vector beam to `self.cycle`.
    #[inline]
    pub fn sync_peripherals(&mut self) {
        let delta = self.cycle.saturating_sub(self.synced_cycle);
        if delta > 0 {
            self.via.tick(delta as u32, &mut self.vector);
            self.synced_cycle = self.cycle;
        }
        let until_irq = self.via.cycles_until_next_irq();
        self.next_irq_cycle = if until_irq == u32::MAX {
            u64::MAX
        } else {
            self.cycle.saturating_add(u64::from(until_irq))
        };
    }

    /// Catch up AY-3-8912 PSG and external audio DAC to `self.cycle`.
    #[inline]
    pub fn sync_audio(&mut self) {
        let delta = self.cycle.saturating_sub(self.audio_synced_cycle);
        if delta > 0 {
            self.audio.tick(delta as u32);
            self.audio_synced_cycle = self.cycle;
        }
    }

    /// Rendered portrait RGBA8888 framebuffer (`WIDTH * HEIGHT * 4`).
    #[must_use]
    pub fn framebuffer(&self) -> &[u8] {
        self.vector.framebuffer()
    }

    /// Rendered portrait RGB888 copy (`WIDTH * HEIGHT * 3`), used by `vexemu-lab`.
    #[must_use]
    pub fn picture_rgb(&self) -> Vec<u8> {
        let fb = self.vector.framebuffer();
        let mut rgb = Vec::with_capacity(WIDTH * HEIGHT * 3);
        for px in fb.as_chunks::<4>().0 {
            rgb.extend_from_slice(&px[..3]);
        }
        rgb
    }

    /// Monochrome P4 phosphor intensity buffer (`WIDTH * HEIGHT`, `0..=255`) for overlay extras.
    #[must_use]
    pub fn intensity_buffer(&self) -> &[u8] {
        self.vector.intensity_buffer()
    }

    /// Interleaved stereo `i16` audio samples generated during the last frame.
    #[must_use]
    pub fn audio_samples(&self) -> &[i16] {
        self.audio.samples()
    }

    /// Serialize the full machine state using `forge-state`.
    #[must_use]
    pub fn save_state(&mut self) -> Vec<u8> {
        self.sync_peripherals();
        self.sync_audio();
        let mut io = StateIo::save();
        self.state(&mut io);
        io.into_bytes()
    }

    /// Restore the full machine state from bytes produced by [`Console::save_state`].
    ///
    /// Leaves the current console untouched if the state is malformed or incompatible.
    ///
    /// # Errors
    /// Returns a human-readable error message if the state stream is invalid.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut probe = self.clone();
        let mut io = StateIo::load(bytes.to_vec());
        probe.state(&mut io);
        if let Some(err) = io.failed() {
            return Err(format!("invalid vexemu savestate: {err}"));
        }
        *self = probe;
        Ok(())
    }
}

impl Stateful for Console {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"VEXM", 1, |io, _| {
            self.cpu.state(io);
            self.via.state(io);
            self.vector.state(io);
            self.audio.state(io);
            for b in &mut self.ram {
                b.state(io);
            }
            self.input.state(io);
            self.cycle.state(io);
            self.synced_cycle.state(io);
            self.next_irq_cycle.state(io);
            if io.loading() {
                self.audio_synced_cycle = self.cycle;
            }
        });
    }
}

/// Internal MC6809 bus view borrowing [`Console`]'s non-CPU fields disjointly so
/// `self.cpu.step(&mut bus)` runs in-place without cloning `Cpu` on every instruction.
struct SystemBus<'a> {
    via: &'a mut Via,
    vector: &'a mut VectorDisplay,
    audio: &'a mut Audio,
    ram: &'a mut [u8; RAM_SIZE],
    exec_rom: &'a [u8; EXEC_SIZE],
    cartridge: &'a Cartridge,
    input: &'a Input,
    cycle: &'a mut u64,
    synced_cycle: &'a mut u64,
    audio_synced_cycle: &'a mut u64,
    next_irq_cycle: &'a mut u64,
    record_exec_reads: bool,
    exec_data_reads: &'a mut Vec<u32>,
}

impl SystemBus<'_> {
    #[inline]
    fn sync_via(&mut self) {
        let delta = self.cycle.saturating_sub(*self.synced_cycle);
        if delta > 0 {
            self.via.tick(delta as u32, self.vector);
            *self.synced_cycle = *self.cycle;
        }
    }

    #[inline]
    fn refresh_next_irq(&mut self) {
        let until_irq = self.via.cycles_until_next_irq();
        *self.next_irq_cycle = if until_irq == u32::MAX {
            u64::MAX
        } else {
            self.cycle.saturating_add(u64::from(until_irq))
        };
    }

    #[inline]
    fn sync_audio(&mut self) {
        let delta = self.cycle.saturating_sub(*self.audio_synced_cycle);
        if delta > 0 {
            self.audio.tick(delta as u32);
            *self.audio_synced_cycle = *self.cycle;
        }
    }
}

impl Bus for SystemBus<'_> {
    #[inline(always)]
    fn read(&mut self, addr: u16) -> u8 {
        *self.cycle += 1;
        if addr < 0x8000 {
            return self.cartridge.read(addr, self.via.pb6_high());
        }
        match addr {
            0xC800..=0xCFFF => self.ram[usize::from(addr & 0x03FF)],
            0xD000..=0xD7FF => {
                self.sync_via();
                let val = self.via.read((addr & 0x000F) as u8, self.audio, self.input);
                self.refresh_next_irq();
                val
            }
            0xE000..=0xFFFF => {
                let b = self.exec_rom[usize::from(addr - 0xE000)];
                if self.record_exec_reads {
                    self.exec_data_reads.push(u32::from(addr));
                }
                b
            }
            _ => 0xFF,
        }
    }

    #[inline(always)]
    fn fetch(&mut self, addr: u16) -> u8 {
        *self.cycle += 1;
        if addr < 0x8000 {
            return self.cartridge.read(addr, self.via.pb6_high());
        }
        match addr {
            0xC800..=0xCFFF => self.ram[usize::from(addr & 0x03FF)],
            0xE000..=0xFFFF => self.exec_rom[usize::from(addr - 0xE000)],
            0xD000..=0xD7FF => {
                self.sync_via();
                self.via.read((addr & 0x000F) as u8, self.audio, self.input)
            }
            _ => 0xFF,
        }
    }

    #[inline(always)]
    fn write(&mut self, addr: u16, val: u8) {
        *self.cycle += 1;
        match addr {
            0xC800..=0xCFFF => {
                self.ram[usize::from(addr & 0x03FF)] = val;
            }
            0xD000..=0xD7FF => {
                self.sync_via();
                let reg = (addr & 0x000F) as u8;
                if self.via.write_touches_audio(reg, val) {
                    self.sync_audio();
                }
                self.via.write(reg, val, self.vector, self.audio);
                self.refresh_next_irq();
            }
            _ => {}
        }
    }

    #[inline(always)]
    fn idle(&mut self, cycles: u32) {
        *self.cycle += u64::from(cycles);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_consoles_are_deterministic_and_savestate_roundtrips_exactly() {
        let rom = vec![0x12u8; 4096];
        let mut a = Console::from_bytes(&rom, Settings::default()).unwrap();
        let mut b = Console::from_bytes(&rom, Settings::default()).unwrap();
        for _ in 0..3 {
            a.run_frame(Input::default());
            b.run_frame(Input::default());
        }
        assert_eq!(a.framebuffer(), b.framebuffer());
        assert_eq!(a.audio_samples(), b.audio_samples());
        assert_eq!(a.cycle(), b.cycle());

        let state = a.save_state();
        a.run_frame(Input::default());
        b.load_state(&state).unwrap();
        b.run_frame(Input::default());
        assert_eq!(a.framebuffer(), b.framebuffer());
        assert_eq!(a.audio_samples(), b.audio_samples());
    }

    #[test]
    fn mc6809_program_driving_via_draws_a_vector_on_the_crt() {
        // Tiny 6809 program placed in EXEC ROM ($F000) that configures VIA and draws one diagonal
        // vector on screen, verifying CPU <-> Bus <-> VIA <-> VectorDisplay end-to-end!
        let mut exec = Box::new([0x12u8; EXEC_SIZE]);
        let prog: &[u8] = &[
            0x86, 0xD0, // LDA #$D0
            0x1F, 0x8B, // TFR A,DP -> direct page = VIA ($D0xx)
            0x86, 0xDF, // LDA #$DF
            0x97, 0x02, // STA <DDRB
            0x86, 0xFF, // LDA #$FF
            0x97, 0x03, // STA <DDRA
            0x86, 0x98, // LDA #$98 (T1 PB7 one-shot + SR Mode 6)
            0x97, 0x0B, // STA <ACR
            0x86, 0xCE, // LDA #$CE (CA2=1 unzero)
            0x97, 0x0C, // STA <PCR
            // Set Z = 120
            0x86, 0x78, // LDA #120
            0x97, 0x01, // STA <ORA
            0x86, 0x04, // LDA #$04 (MUX on, SEL=Z)
            0x97, 0x00, // STA <ORB
            0x86, 0x05, // LDA #$05 (MUX off)
            0x97, 0x00, // STA <ORB
            // Set Y = +80
            0x86, 0x50, // LDA #80
            0x97, 0x01, // STA <ORA
            0x0F, 0x00, // CLR <ORB (MUX on, SEL=Y)
            0x86, 0x01, // LDA #$01 (MUX off)
            0x97, 0x00, // STA <ORB
            // Set X = +80, SR = $FF, T1 = 100
            0x86, 0x50, // LDA #80
            0x97, 0x01, // STA <ORA
            0x86, 0xFF, // LDA #$FF
            0x97, 0x0A, // STA <SR
            0x86, 0x64, // LDA #100
            0x97, 0x04, // STA <T1CL
            0x0F, 0x05, // CLR <T1CH (starts ramp!)
            0x20, 0xFE, // BRA * (idle)
        ];
        exec[0x1000..0x1000 + prog.len()].copy_from_slice(prog);
        exec[0x1FFE] = 0xF0;
        exec[0x1FFF] = 0x00;

        let mut console = Console::from_bytes(&[0u8; 4096], Settings::default()).unwrap();
        console.install_external_exec(exec);
        console.run_frame(Input::default());

        let lit = console.intensity_buffer().iter().filter(|&&v| v > 0).count();
        assert!(lit > 40, "expected drawn vector pixels from 6809 program, got {lit}");
    }
}
