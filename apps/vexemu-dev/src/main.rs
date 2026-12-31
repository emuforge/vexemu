//! Headless developer CLI (`vexemu-dev`) for running cartridges, timing builds, inspecting
//! EXEC boundary calls, saving PPM screenshots, speaking `forge/tools/builds.py`'s `verify`,
//! `core`, `reload`, and `run` protocol, and comparing our built-in EXEC against a developer's
//! own dump via `forge-firmware` (`--features firmware`).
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

const USAGE: &str = "\
Usage:
  vexemu-dev run <rom> [--frames N] [--headless] [--screenshot PATH.ppm] [--us] [--ram] [--exec-calls] [--press-b4] [--firmware PATH]
  vexemu-dev verify <rom> [--frames N] [--out FILE]
  vexemu-dev core <rom> [--frames N] [--headless] [--out FILE]
  vexemu-dev reload <rom> [--frames N]
  vexemu-dev compare <rom> --firmware PATH [--frames N] [--detail N] [--only HEX]";

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2);
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        "run" => cmd_run(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "core" => cmd_core(&args[1..]),
        "reload" => cmd_reload(&args[1..]),
        "compare" => cmd_compare(&args[1..]),
        _ => usage(),
    }
}

#[inline]
fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_update(0xCBF2_9CE4_8422_2325, bytes)
}

fn hash_audio(samples: &[i16]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for &s in samples {
        h = fnv1a_update(h, &s.to_le_bytes());
    }
    h
}

fn hash_core_observable(console: &Console) -> u64 {
    let mut h = fnv1a(&console.ram);
    h = fnv1a_update(h, &console.cpu.pc.to_le_bytes());
    h = fnv1a_update(h, &console.cpu.s.to_le_bytes());
    h = fnv1a_update(h, &console.cpu.u.to_le_bytes());
    h = fnv1a_update(h, &console.cpu.x.to_le_bytes());
    h = fnv1a_update(h, &console.cpu.y.to_le_bytes());
    h = fnv1a_update(h, &[console.cpu.a, console.cpu.b, console.cpu.dp, console.cpu.cc]);
    h = fnv1a_update(h, &console.cycle().to_le_bytes());
    for seg in console.vector_segments() {
        h = fnv1a_update(h, &seg.x0.to_le_bytes());
        h = fnv1a_update(h, &seg.y0.to_le_bytes());
        h = fnv1a_update(h, &seg.x1.to_le_bytes());
        h = fnv1a_update(h, &seg.y1.to_le_bytes());
        h = fnv1a_update(h, &[seg.intensity]);
    }
    let audio_h = hash_audio(console.audio_samples());
    fnv1a_update(h, &audio_h.to_le_bytes())
}

/// Deterministic gameplay input script that gets past title screens (`Select_Game` / button 4)
/// and exercises joystick + all four buttons during play so benchmarks measure real gameplay.
fn script_input(frame: usize) -> Input {
    if frame < 100 {
        return Input::default();
    }
    // Tap Button 4 periodically around frames 100..220 to enter gameplay.
    if frame < 220 {
        let b4 = if ((frame - 100) % 30) < 6 { 0x08 } else { 0 };
        return Input { ports: [Controller { x: 0, y: 0, buttons: b4 }, Controller::default()] };
    }
    // Deterministic xorshift-like stimulus updated every 8 frames so games actually move & shoot.
    let mut v = ((frame / 8) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A;
    v ^= v >> 12;
    v ^= v << 25;
    v ^= v >> 27;
    let x = match v & 3 {
        1 => -100,
        2 => 100,
        _ => 0,
    };
    let y = match (v >> 2) & 3 {
        1 => -100,
        2 => 100,
        _ => 0,
    };
    let buttons = (((v >> 4) & 0x0F) as u8) & if (frame % 6) < 3 { 0x0F } else { 0x05 };
    Input { ports: [Controller { x, y, buttons }, Controller::default()] }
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
    let mut frames: usize = 600;
    let mut headless = false;
    let mut screenshot: Option<PathBuf> = None;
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
            "--headless" => headless = true,
            "--screenshot" => {
                i += 1;
                screenshot = Some(PathBuf::from(args.get(i).ok_or("--screenshot needs a path")?));
            }
            "--us" | "--ram" => {}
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
        let input = if press_b4 {
            let buttons = if (f % 30) < 5 { 0x08 } else { 0 };
            Input { ports: [Controller { x: 0, y: 0, buttons }, Controller::default()] }
        } else {
            script_input(f)
        };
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
                } else if !console.has_external_exec() && prev_pc >= 0xF000 {
                    let before = console.cpu.pc;
                    let _ = console.step_instruction();
                    if console.peek(before) == 0x39 {
                        *unhandled_exec.entry(before).or_default() += 1;
                    }
                } else {
                    let _ = console.step_instruction();
                }
            }
            console.finish_frame_step();
        } else {
            console.run_frame_with_raster(input, !headless);
        }
    }

    let elapsed = t0.elapsed();
    let ram_hash = fnv1a(&console.ram);
    let us_per_frame = elapsed.as_secs_f64() * 1_000_000.0 / (frames.max(1) as f64);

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

    // Final line is JSON matching `forge/tools/builds.py run` (`"us"` and `"ram"`).
    println!("{{\"us\":{us_per_frame:.2},\"ram\":\"{ram_hash:016x}\",\"frames\":{frames}}}");
    Ok(())
}

fn parse_common(args: &[String]) -> Result<(PathBuf, usize, Option<PathBuf>, bool), String> {
    let mut rom_path: Option<PathBuf> = None;
    let mut frames: usize = 600;
    let mut out: Option<PathBuf> = None;
    let mut headless = false;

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
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).ok_or("--out needs a path")?));
            }
            "--headless" => headless = true,
            s if s.starts_with('-') => return Err(format!("unknown option: {s}")),
            s => rom_path = Some(PathBuf::from(s)),
        }
        i += 1;
    }
    Ok((rom_path.ok_or("missing ROM path")?, frames, out, headless))
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let (rom_path, frames, out, _) = parse_common(args)?;
    let rom = forge_app::files::read_game(&rom_path, &["vec", "bin", "rom"])?;

    if let Some(out_path) = out {
        let mut console =
            Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
        let mut buf = Vec::with_capacity(frames * 32);
        for f in 0..frames {
            console.run_frame(script_input(f));
            let mem_h = fnv1a(&console.ram);
            let pic_h = fnv1a(console.framebuffer());
            let snd_h = hash_audio(console.audio_samples());
            let st_h = fnv1a(&console.save_state());
            buf.extend_from_slice(&mem_h.to_le_bytes());
            buf.extend_from_slice(&pic_h.to_le_bytes());
            buf.extend_from_slice(&snd_h.to_le_bytes());
            buf.extend_from_slice(&st_h.to_le_bytes());
        }
        std::fs::write(&out_path, buf).map_err(|e| format!("{}: {e}", out_path.display()))?;
        return Ok(());
    }

    let mut a = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    let mut b = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    for f in 0..frames {
        let inp = script_input(f);
        a.run_frame(inp);
        b.run_frame(inp);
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

fn cmd_core(args: &[String]) -> Result<(), String> {
    let (rom_path, frames, out, headless) = parse_common(args)?;
    let out_path = out.ok_or("core requires --out FILE")?;
    let rom = forge_app::files::read_game(&rom_path, &["vec", "bin", "rom"])?;
    let mut console = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(frames * 8);
    for f in 0..frames {
        console.run_frame_with_raster(script_input(f), !headless);
        let h = hash_core_observable(&console);
        buf.extend_from_slice(&h.to_le_bytes());
    }
    std::fs::write(&out_path, buf).map_err(|e| format!("{}: {e}", out_path.display()))?;
    Ok(())
}

fn cmd_reload(args: &[String]) -> Result<(), String> {
    let (rom_path, frames, _, _) = parse_common(args)?;
    let half = frames / 2;
    let rom = forge_app::files::read_game(&rom_path, &["vec", "bin", "rom"])?;

    let mut a = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    for f in 0..half {
        a.run_frame(script_input(f));
    }
    let state = a.save_state();
    let mut b = Console::from_bytes(&rom, Settings::default()).map_err(|e| e.to_string())?;
    b.load_state(&state)?;

    for f in half..frames {
        let inp = script_input(f);
        a.run_frame(inp);
        b.run_frame(inp);
        if a.framebuffer() != b.framebuffer()
            || a.ram != b.ram
            || a.audio_samples() != b.audio_samples()
        {
            return Err(format!("savestate reload diverged at frame {f}"));
        }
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
