# Performance

How `vexemu-core` and its shared dependencies were profiled and optimized without changing a single
bit of emulated output.

## Methodology

Every optimization round follows the emuforge optimization loop:

1. Profile real games in active gameplay with `perf record` / `perf stat` (`cycles:u`,
   `instructions:u`) using `vexemu-dev` (deterministic gameplay stimulus entering play past title
   screens).
2. Compare every frame of the new build against the saved baseline build with
   `forge/tools/builds.py compare --headless` (hashing RAM, RGBA framebuffer, stereo audio, full
   savestate, and headless observable state on every frame) plus `builds.py reload` (mid-run
   savestate reload).
3. Time both builds across the 8-game mixed suite (`Armor Attack`, `Pole Position`, `WebWars`,
   `Star Castle`, `Berzerk`, `Spike`, `Spinball`, `Mine Storm II`, 1,200 frames each) and check
   whole-app real-time CPU usage in `vexemu`.

## What helped (all verified 100% bit-exact)

| Round | Change | Why output cannot change | Cumulative geomean (CPU mode) |
|---|---|---|---|
| Baseline | Full-screen 307,200-pixel decay + RGBA LUT, audio ticked on every VIA access, `Cpu::clone()` per instruction | - | `1.000×` |
| 1 | **Sparse CRT pixel list (`VectorDisplay::lit_pixels`)** in `crates/vexemu-core/src/vector.rs`: tracks only non-zero pixels (~2–3% of the 480×640 screen) for decay and inline RGBA LUT updates, rebuilding on savestate load | Zero pixels decay to zero and map to `[0, 0, 0, 255]`; only non-zero pixels change on decay or segment rasterization | `0.524×` (1.91× faster) |
| 2 | **Lazy audio synchronization + VIA fast path** in `crates/vexemu-core/src/{lib.rs,via.rs,exec.rs}`: separates `audio_synced_cycle` from VIA/vector sync so tight `$D00D` flag-polling loops no longer tick `Audio` every 6 cycles; skips VIA timer-split loop when no timer/SR expires | AY-3-8912 and DAC state can only be modified by PSG bus writes (`BDIR=1`), CD4052B channel-3 writes, savestates, or end-of-frame sample readout | `0.371×` (with Round 3) |
| 3 | **O(1) `forge-ym2149::clock_many`** in `forge/crates/forge-ym2149`: advances tone, noise, and envelope counters directly with power-of-2 prescale shifts and re-mixes output only when a generator state changes (verified against single-clock stepping across 900 randomized period-lowering cases on all 3 chips) | Counters are piecewise-constant between writes; wrapping math matches 1-clock iteration identically | `0.371×` (2.70× faster) |
| 4 | **Disjoint-borrow `SystemBus`, branchless cartridge banks, and guarded EXEC trap** in `crates/vexemu-core/src/{lib.rs,cartridge.rs,via.rs}`: eliminates `Cpu::clone()` per instruction, pre-mirrors 2×32 KiB cartridge banks for bounds-check-free fetches, guards `try_exec_trap` on `pc >= $E000`, and short-circuits `cycles_until_next_irq` when `IER == 0` | Exact same bus semantics and instruction execution; bank contents are immutable after load | `0.344×` (2.91× faster) |
| 5 | **Deferred single-pass RGBA flush, interior segment fast path, and `Via::tick` cold-path split** in `crates/vexemu-core/src/{vector.rs,via.rs}`: defers `P4_LUT` RGBA writes from decay and per-pixel `plot_glow` to one final pass over `lit_pixels`, hoists `halo` and eliminates per-pixel border checks for interior segments, and outlines the timer/SR event loop (`tick_events`) | Every surviving pixel in `lit_pixels` gets its exact final `P4_LUT[intensity[idx]]` once; zeroed pixels are cleared during decay; linear Q8 stepping keeps interior segments strictly within `1..WIDTH-1` × `1..HEIGHT-1` | `0.318×` (3.14× faster) |

## Measured results

Measured on Linux x86-64 (Intel Arc A750 desktop, release build, 1,200 frames per game):

| Game | Baseline CPU | Optimized CPU | Ratio | Baseline Headless | Optimized Headless | Ratio |
|---|---:|---:|---:|---:|---:|---:|
| Armor Attack | 271.9 µs/f | 89.0 µs/f | 0.327× | 89.0 µs/f | 42.1 µs/f | 0.473× |
| Pole Position | 322.5 µs/f | 112.9 µs/f | 0.350× | 119.7 µs/f | 67.1 µs/f | 0.560× |
| WebWars | 378.1 µs/f | 159.3 µs/f | 0.421× | 160.8 µs/f | 82.2 µs/f | 0.511× |
| Star Castle | 302.5 µs/f | 88.3 µs/f | 0.292× | 127.3 µs/f | 64.3 µs/f | 0.505× |
| Berzerk | 270.7 µs/f | 72.8 µs/f | 0.269× | 99.8 µs/f | 50.0 µs/f | 0.501× |
| Spike | 321.4 µs/f | 104.5 µs/f | 0.325× | 158.8 µs/f | 87.9 µs/f | 0.554× |
| Spinball | 395.6 µs/f | 152.7 µs/f | 0.386× | 202.4 µs/f | 106.9 µs/f | 0.528× |
| Mine Storm II | 252.9 µs/f | 63.4 µs/f | 0.251× | 86.2 µs/f | 42.1 µs/f | 0.488× |
| **Geometric mean** | - | - | **0.318× (3.14×)** | - | - | **0.514× (1.94×)** |

Hardware counters (`perf stat`, 3,000 frames):

- **Armor Attack (CPU mode):** `4.13B → 1.40B` user cycles (`2.95×` fewer), `12.96B → 4.57B` instructions (`2.84×` fewer), IPC `3.27`.
- **WebWars (headless / GPU-vectors core):** `2.36B → 1.22B` user cycles (`1.94×` fewer), `6.35B → 3.95B` instructions (`1.61×` fewer), IPC `2.69 → 3.24`.

Whole-app real-time measurement (`vexemu --frames 200`, 4.02 s at 50 Hz, OpenGL 4.6 + PulseAudio 48 kHz + gamepad):

- **CPU mode:** `52.5 ms` user CPU over 4.02 s (`~1.3%` user CPU, `0` late frames, `0` audio underruns).
- **GPU vectors On (zero-copy Vulkan/OpenGL sharing):** `87.8 ms` user CPU over 4.02 s including one-time Vulkan initialization (`~1%` steady-state, `0` late frames, `0` audio underruns).
