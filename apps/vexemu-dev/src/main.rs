//! Headless developer CLI (`vexemu-dev`) for running cartridges, timing builds, inspecting
//! EXEC boundary calls, saving PPM/BMP screenshots, and comparing our built-in EXEC against a
//! developer's own dump via `forge-firmware` (`--features firmware`).
#![forbid(unsafe_code)]

#[cfg(feature = "firmware")]
mod compare;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use vexemu_core::{Console, Controller, HEIGHT, Input, Settings, WIDTH};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ! {
    eprintln!(
        "\
Usage:
  vexemu-dev run <rom> [--frames N] [--screenshot PATH.ppm] [--us] [--ram] [--exec-calls] [--press-b4] [--firmware PATH]
  vexemu-dev verify <rom> [--frames N]
  vexemu-dev reload <rom> [--frames N]
  vexemu-dev compare <rom> --firmware PATH [--frames N] [--detail N] [--only HEX]"
    );
    std::process::exit(2);
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "run" => cmd_run(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "reload" => cmd_reload(&args[1..]),
        "compare" => cmd_compare(&args[1..]),
        _ => usage(),
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3))
}

fn write_ppm(path: &Path, rgba: &[u8]) -> Result<(), String> {
    let mut out = Vec::with_capacity(32 + WIDTH * HEIGHT * 3);
    out.extend_from_slice(format!("P6\n{WIDTH} {HEIGHT}\n255\n").as_bytes());
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&px[..3]);
    }
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames: usize = 120;
    let mut screenshot: Option<PathBuf> = None;
    let mut show_us = false;
    let mut show_ram = false;
    let mut trace_exec = false;
    let mut press_b4 = false;
    let mut fw_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                i += 1;
                frames = args
                    .get(i)
                    .ok_or("--frames needs a value")?
                    .parse()
                    .map_err(|_| "invalid --frames")?;
            }
            "--screenshot" => {
                i += 1;
                screenshot = Some(PathBuf::from(args.get(i).ok_or("--screenshot needs a path")?));
            }
            "--us" => show_us = true,
            "--ram" => show_ram = true,
            "--exec-calls" => trace_exec = true,
            "--press-b4" => press_b4 = true,
            "--firmware" => {
                i += 1;
                fw_path = Some(PathBuf::from(args.get(i).ok_or("--firmware needs a path")?));
            }
            s if s.starts_with('-') => return Err(format!("unknown option: {s}")),
            s => rom_path = Some(PathBuf::from(s)),
        }
        i += 1;
    }

    let rom_path = rom_path.ok_or("missing ROM path")?;
    let rom = forge_app::files::read_game(&rom_path, &["vec", "bin", "rom"])?;
    let mut console = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;

    if let Some(fw) = fw_path {
        #[cfg(feature = "firmware")]
        {
            let exec = compare::load_external_exec(&fw)?;
            console.install_external_exec(exec);
        }
        #[cfg(not(feature = "firmware"))]
        {
            let _ = fw;
            return Err("rebuild vexemu-dev with --features firmware to use --firmware".into());
        }
    }

    let mut exec_counts: BTreeMap<u16, u64> = BTreeMap::new();
    let mut unhandled_exec: BTreeMap<u16, u64> = BTreeMap::new();
    let t0 = Instant::now();

    for f in 0..frames {
        let buttons = if press_b4 && (f % 30) < 5 { 0x08 } else { 0 };
        let input = Input { ports: [Controller { x: 0, y: 0, buttons }, Controller::default()] };
        if trace_exec {
            let target = console.begin_frame_step(input);
            while console.cycle() < target {
                let prev_pc = console.cpu.pc;
                if prev_pc < 0xE000 {
                    let _ = console.step_instruction();
                    let next_pc = console.cpu.pc;
                    if next_pc >= 0xE000 {
                        *exec_counts.entry(next_pc).or_default() += 1;
                    }
                } else {
                    if !console.has_external_exec() && prev_pc >= 0xF000 {
                        let before = console.cpu.pc;
                        let _ = console.step_instruction();
                        // If the built-in EXEC had no handler, it executed an RTS directly.
                        if console.peek(before) == 0x39 {
                            *unhandled_exec.entry(before).or_default() += 1;
                        }
                    } else {
                        let _ = console.step_instruction();
                    }
                }
            }
            console.finish_frame_step();
        } else {
            console.run_frame(input);
        }
    }

    let elapsed = t0.elapsed();
    let lit = console.intensity_buffer().iter().filter(|&&v| v > 0).count();
    let pic_hash = fnv1a(console.framebuffer());
    let ram_hash = fnv1a(&console.ram);
    let us_per_frame = elapsed.as_secs_f64() * 1_000_000.0 / (frames.max(1) as f64);

    if show_us || show_ram {
        print!("pic={pic_hash:016x} lit={lit}");
        if show_ram {
            print!(" ram={ram_hash:016x}");
        }
        if show_us {
            print!(" us={us_per_frame:.1}");
        }
        println!();
    } else {
        println!(
            "frames={frames} pic={pic_hash:016x} ram={ram_hash:016x} lit={lit} segs={} pc=${:04X} us/frame={us_per_frame:.1}",
            console.vector.segments().len(),
            console.cpu.pc
        );
    }

    if trace_exec {
        println!("EXEC entries called from cartridge:");
        for (addr, count) in &exec_counts {
            println!("  ${addr:04X}: {count}");
        }
        if !unhandled_exec.is_empty() {
            println!("Unhandled EXEC entries (fell through to RTS):");
            for (addr, count) in &unhandled_exec {
                println!("  ${addr:04X}: {count}");
            }
        }
    }

    if let Some(out) = screenshot {
        write_ppm(&out, console.framebuffer())?;
    }
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let rom_path = args.first().ok_or("missing ROM path")?;
    let frames: usize =
        args.windows(2).find(|w| w[0] == "--frames").and_then(|w| w[1].parse().ok()).unwrap_or(120);
    let rom = forge_app::files::read_game(Path::new(rom_path), &["vec", "bin", "rom"])?;

    let mut a = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    let mut b = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    for _ in 0..frames {
        a.run_frame(Input::default());
        b.run_frame(Input::default());
    }
    if a.framebuffer() != b.framebuffer()
        || a.ram != b.ram
        || a.audio_samples() != b.audio_samples()
    {
        return Err("determinism check failed".into());
    }
    println!("verify ok: {frames} frames identical (pic={:016x})", fnv1a(a.framebuffer()));
    Ok(())
}

fn cmd_reload(args: &[String]) -> Result<(), String> {
    let rom_path = args.first().ok_or("missing ROM path")?;
    let frames: usize =
        args.windows(2).find(|w| w[0] == "--frames").and_then(|w| w[1].parse().ok()).unwrap_or(120);
    let half = frames / 2;
    let rom = forge_app::files::read_game(Path::new(rom_path), &["vec", "bin", "rom"])?;

    let mut a = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    for _ in 0..half {
        a.run_frame(Input::default());
    }
    let state = a.save_state();
    let mut b = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    b.load_state(&state)?;

    for _ in half..frames {
        a.run_frame(Input::default());
        b.run_frame(Input::default());
    }
    if a.framebuffer() != b.framebuffer()
        || a.ram != b.ram
        || a.audio_samples() != b.audio_samples()
    {
        return Err("savestate reload check diverged".into());
    }
    println!(
        "reload ok: {frames} frames matched across state reload (pic={:016x})",
        fnv1a(a.framebuffer())
    );
    Ok(())
}

fn cmd_compare(args: &[String]) -> Result<(), String> {
    #[cfg(not(feature = "firmware"))]
    {
        let _ = args;
        Err("rebuild vexemu-dev with --features firmware to run compare".into())
    }
    #[cfg(feature = "firmware")]
    {
        let mut rom_path: Option<PathBuf> = None;
        let mut fw_path: Option<PathBuf> = None;
        let mut frames: usize = 600;
        let mut detail: usize = 8;
        let mut only: Option<u32> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--firmware" => {
                    i += 1;
                    fw_path = Some(PathBuf::from(args.get(i).ok_or("--firmware needs a path")?));
                }
                "--frames" => {
                    i += 1;
                    frames = args
                        .get(i)
                        .ok_or("--frames needs a value")?
                        .parse()
                        .map_err(|_| "invalid --frames")?;
                }
                "--detail" => {
                    i += 1;
                    detail = args
                        .get(i)
                        .ok_or("--detail needs a value")?
                        .parse()
                        .map_err(|_| "invalid --detail")?;
                }
                "--only" => {
                    i += 1;
                    let hex = args.get(i).ok_or("--only needs hex address")?;
                    only = Some(
                        u32::from_str_radix(
                            hex.trim_start_matches("0x").trim_start_matches('$'),
                            16,
                        )
                        .map_err(|_| "invalid --only hex")?,
                    );
                }
                s if s.starts_with('-') => return Err(format!("unknown option: {s}")),
                s => rom_path = Some(PathBuf::from(s)),
            }
            i += 1;
        }
        let rom_path = rom_path.ok_or("missing ROM path")?;
        let fw_path = fw_path.ok_or("missing --firmware PATH")?;
        compare::run_compare(&rom_path, &fw_path, frames, detail, only)
    }
}
