//! Developer-only boundary comparison of our built-in EXEC replacement against a dump of a
//! developer's own Vectrex EXEC ROM, using `forge-firmware`.
//!
//! Only compiled when `--features firmware` is explicitly passed. Never logs instructions inside
//! the external ROM or reveals any of its bytes.
#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::path::Path;

use forge_firmware::{Call, Known, Memory, Options, Register, Watched, compare, identify};
use vexemu_core::{CYCLES_PER_FRAME, Console, Controller, EXEC_SIZE, Input, Settings};

/// Known good Vectrex EXEC ROM SHA-1 digests (facts only; no ROM bytes are in this repository).
const KNOWN_EXECS: &[Known] = &[
    Known { sha1: "65d07426b520ddd3115d40f255511e0fd2e20ae7", name: "Vectrex EXEC (standard)" },
    Known {
        sha1: "ba13fb572f37d623b9b24e3d0a0c4b23920b039d",
        name: "Vectrex EXEC (rev 1 / standard)",
    },
    Known {
        sha1: "e8f59326a8f14764c33f4a19942254c38c7e4e2a",
        name: "Vectrex EXEC (fast boot / alt)",
    },
];

/// Wrapper implementing [`forge_firmware::Watched`] around [`Console`].
#[derive(Clone)]
struct WatchedVectrex {
    console: Console,
}

impl Watched for WatchedVectrex {
    fn begin_frame(&mut self, input: u32) -> u64 {
        let p1_buttons = (input & 0x0F) as u8;
        let x = match (input >> 4) & 3 {
            1 => 127,
            2 => -127,
            _ => 0,
        };
        let y = match (input >> 6) & 3 {
            1 => 127,
            2 => -127,
            _ => 0,
        };
        let inp =
            Input { ports: [Controller { x, y, buttons: p1_buttons }, Controller::default()] };
        self.console.begin_frame_step(inp)
    }

    fn end_frame(&mut self) {
        self.console.finish_frame_step();
    }

    fn step(&mut self) -> bool {
        let prev_pc = self.console.cpu.pc;
        let _ = self.console.step_instruction();
        // True if hardware interrupt vectoring occurred (not common on Vectrex retail games).
        let _ = prev_pc;
        false
    }

    fn cycles(&self) -> u64 {
        self.console.cycle()
    }

    fn frame_cycles(&self) -> u64 {
        u64::from(CYCLES_PER_FRAME)
    }

    fn pc(&self) -> u32 {
        u32::from(self.console.cpu.pc)
    }

    fn sp(&self) -> u32 {
        u32::from(self.console.cpu.s)
    }

    fn in_firmware(&self, address: u32) -> bool {
        address >= 0xE000
    }

    fn entered(&self, from: u32) -> Option<Call> {
        let entry = self.pc();
        if !self.in_firmware(entry) || self.in_firmware(from) {
            return None;
        }
        // Standard MC6809 JSR/BSR/LBSR pushes a 2-byte return address onto S;
        // back = S + 2 is the stack pointer once the called routine executes RTS.
        Some(Call { entry, from, back: (self.sp() + 2) & 0xFFFF })
    }

    fn registers(&self) -> Vec<Register> {
        let c = &self.console.cpu;
        vec![
            Register { name: "A", value: u64::from(c.a), bytes: 1, compared: 0xFF },
            Register { name: "B", value: u64::from(c.b), bytes: 1, compared: 0xFF },
            Register { name: "DP", value: u64::from(c.dp), bytes: 1, compared: 0xFF },
            Register { name: "X", value: u64::from(c.x), bytes: 2, compared: 0xFFFF },
            Register { name: "Y", value: u64::from(c.y), bytes: 2, compared: 0xFFFF },
            Register { name: "U", value: u64::from(c.u), bytes: 2, compared: 0xFFFF },
            Register { name: "CC", value: u64::from(c.cc), bytes: 1, compared: 0xFF },
        ]
    }

    fn take_registers(&mut self, from: &Self) {
        let src = &from.console.cpu;
        let dst = &mut self.console.cpu;
        dst.a = src.a;
        dst.b = src.b;
        dst.dp = src.dp;
        dst.x = src.x;
        dst.y = src.y;
        dst.u = src.u;
        dst.cc = src.cc;
    }

    fn memories(&self) -> Vec<Memory<'_>> {
        let v = &self.console.via;
        let bx =
            (self.console.vector.x >> 6).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let by =
            (self.console.vector.y >> 6).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let [bx_hi, bx_lo] = bx.to_be_bytes();
        let [by_hi, by_lo] = by.to_be_bytes();
        // Observable VIA + CRT beam state:
        // [0] ORB, [1] ORA, [2] DDRB, [3] DDRA, [4] T1L_lo (scale), [5] T1L_hi,
        // [6] ACR, [7] PCR, [8] Y_sh, [9] Z_sh (intensity), [10..11] beam_x/64, [12..13] beam_y/64
        let via_beam = vec![
            v.orb,
            v.ora,
            v.ddrb,
            v.ddra,
            (v.t1l & 0xFF) as u8,
            (v.t1l >> 8) as u8,
            v.acr,
            v.pcr,
            v.y_sh as u8,
            v.z_sh as u8,
            bx_hi,
            bx_lo,
            by_hi,
            by_lo,
        ];
        vec![
            Memory {
                name: "ram",
                base: 0xC800,
                bytes: Cow::Borrowed(&self.console.ram),
                stack: true,
                followed: true,
            },
            Memory {
                name: "via_beam",
                base: 0xD000,
                bytes: Cow::Owned(via_beam),
                stack: false,
                followed: false,
            },
        ]
    }

    fn take_memory(&mut self, name: &str, from: &Self) {
        if name == "ram" {
            self.console.ram = from.console.ram;
        }
    }

    fn note_reads(&mut self) {
        self.console.set_record_exec_reads(true);
    }

    fn take_reads(&mut self) -> Vec<u32> {
        let reads = self.console.take_exec_data_reads();
        self.console.set_record_exec_reads(false);
        reads
    }

    fn firmware_byte(&self, address: u32) -> u8 {
        self.console.exec_rom_byte(address as u16)
    }

    fn use_ours(&mut self) {
        self.console.switch_to_builtin_exec();
    }
}

/// Load an 8 KiB developer EXEC dump from disk (checking size and reporting its hash identity).
pub fn load_external_exec(path: &Path) -> Result<Box<[u8; EXEC_SIZE]>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() != EXEC_SIZE {
        return Err(format!(
            "{}: expected {EXEC_SIZE} bytes for Vectrex EXEC ROM, got {}",
            path.display(),
            bytes.len()
        ));
    }
    match identify(&bytes, KNOWN_EXECS) {
        Ok(name) => eprintln!("firmware: {name}"),
        Err(sha1) => eprintln!("firmware: unrecognized SHA-1 {sha1} (continuing)"),
    }
    let mut boxed = Box::new([0u8; EXEC_SIZE]);
    boxed.copy_from_slice(&bytes);
    Ok(boxed)
}

/// Run `forge-firmware` call-by-call boundary comparison on `rom_path` with `fw_path`.
pub fn run_compare(
    rom_path: &Path,
    fw_path: &Path,
    frames: usize,
    detail: usize,
    only: Option<u32>,
) -> Result<(), String> {
    let rom = forge_app::files::read_game(rom_path, &["vec", "bin", "rom"])?;
    let exec = load_external_exec(fw_path)?;
    let mut console = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    console.install_external_exec(exec);

    let mut machine = WatchedVectrex { console };
    let opts = Options { frames, detail, only, ..Options::default() };
    let report = compare(
        &mut machine,
        &|frame| {
            let mut bits = if (frame % 60) < 5 { 0x08u32 } else { 0 };
            if (850..870).contains(&frame) {
                bits |= 0x04 | (1 << 4); // P1 Button 3 (Thrust/A) + right
            } else if (870..890).contains(&frame) {
                bits |= 0x04 | 0x08 | (2 << 4); // P1 Button 3 + Button 4 + left
            }
            bits
        },
        &opts,
    );
    print!("{}", report.text());
    Ok(())
}
