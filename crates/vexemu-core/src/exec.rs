//! Built-in open-source GCE Vectrex EXEC BIOS replacement (`$E000–$FFFF`).
//!
//! Written from scratch from public GCE Vectrex Programmer's Manual specifications, chip data
//! sheets, and black-box boundary observations (zero GCE EXEC bytes, zero disassemblies, and
//! omitting the copyrighted built-in *Mine Storm* game).
//!
//! ## Architecture
//! - The 8 KiB EXEC image (`$E000–$FFFF`) holds hardware interrupt vectors (`$FFF2–$FFFF`),
//!   clean-room mathematical lookup tables (sine/cosine, 12-TET AY-3-8912 note periods), and
//!   original open-source intro music/ADSR/twang tables at the documented public addresses so
//!   cartridges that reference them directly work naturally.
//! - When our built-in EXEC is active (`!console.has_external_exec()`), execution landing on a
//!   documented EXEC entry point in `$F000–$FFFF` invokes the corresponding Rust implementation,
//!   which drives the real 6522 VIA, analog vector beam, AY-3-8912 PSG, and system RAM variables
//!   (`$C800–$C87F`) directly, then returns via the hardware stack (`S`).
//! - When `vexemu-dev --features firmware` installs an external developer EXEC dump, all built-in
//!   traps are disabled and the MC6809 CPU executes the external ROM natively byte-for-byte.
#![forbid(unsafe_code)]

use crate::Console;
use crate::via::irq_bit;

// ---- Documented public Vectrex system RAM addresses ($C800-$CBFF) ----

/// AY-3-8912 register shadow (`R0..=R13`, 14 bytes).
pub const VEC_SND_SHADOW: u16 = 0xC800;
/// Current combined button state (active HIGH: bits 0..3 P1, bits 4..7 P2).
pub const VEC_BTN_STATE: u16 = 0xC80F;
/// Previous frame combined button state.
pub const VEC_PREV_BTNS: u16 = 0xC810;
/// Button transition bitmask (`current & !previous`, or masked per `Read_Btns_Mask`).
pub const VEC_BUTTONS: u16 = 0xC811;
/// Individual button bytes (`$C812..=$C819`: P1 B1..B4, P2 B1..B4).
pub const VEC_BUTTON_1_1: u16 = 0xC812;
/// Analog joystick resolution step (`0` = full 8-bit, non-zero = bitmask threshold).
pub const VEC_JOY_RESLTN: u16 = 0xC81A;
/// Joystick axis values (`$C81B..=$C81E`: P1 X, P1 Y, P2 X, P2 Y).
pub const VEC_JOY_1_X: u16 = 0xC81B;
/// Joystick mux enable bytes (`$C81F..=$C822`: `0` = skip, `1/3/5/7` = channel `0..3`).
pub const VEC_JOY_MUX_1_X: u16 = 0xC81F;
/// Misc vector count (`$C823`).
pub const VEC_MISC_COUNT: u16 = 0xC823;
/// Enable zero-ref in `Check0Ref` (`$C824`).
pub const VEC_0REF_ENABLE: u16 = 0xC824;
/// 16-bit refresh loop counter incremented by `Wait_Recal` (`$C825–$C826`).
pub const VEC_LOOP_COUNT: u16 = 0xC825;
/// Last CRT beam brightness set by `Intensity_a` (`$C827`).
pub const VEC_BRIGHTNESS: u16 = 0xC827;
/// Dot dwell cycles (`$C828`).
pub const VEC_DOT_DWELL: u16 = 0xC828;
/// Pattern byte for `Draw_Pat_VL` (`$C829`).
pub const VEC_PATTERN: u16 = 0xC829;
/// Raster text height (signed, typically `-8` = `$F8`) and width/scale (`$C82A–$C82B`).
pub const VEC_TEXT_HEIGHT: u16 = 0xC82A;
/// Raster text width / horizontal velocity (`$C82B`).
pub const VEC_TEXT_WIDTH: u16 = 0xC82B;
/// Temporary string pointer (`$C82C–$C82D`).
pub const VEC_STR_PTR: u16 = 0xC82C;
/// Six 8-bit countdown timers (`$C82E..=$C833`).
pub const VEC_COUNTERS: u16 = 0xC82E;
/// Rise/run temporary (`$C83C`, right after `Vec_RiseRun_Len`).
pub const VEC_RISERUN_TMP: u16 = 0xC83C;
/// Rotation angle (`0..=63` = `0..360°`, `$C836`).
pub const VEC_ANGLE: u16 = 0xC836;
/// Run (sin) index (`$C837–$C838`) and Rise (cos) index (`$C839–$C83A`).
pub const VEC_RUN_INDEX: u16 = 0xC837;
/// Rise (cos) index (`$C839–$C83A`).
pub const VEC_RISE_INDEX: u16 = 0xC839;
/// Length for `Rise_Run_Len` (`$C83B`).
pub const VEC_RISERUN_LEN: u16 = 0xC83B;
/// Refresh rate Timer 2 reload (`$C83D` = T2CL, `$C83E` = T2CH; default `$30, $75` = 30,000).
pub const VEC_RFRSH: u16 = 0xC83D;
/// Music work area (`$C83F..=$C84C`, 14 bytes mirrored to AY registers in reverse order `R13..R0`).
pub const VEC_MUSIC_WORK: u16 = 0xC83F;
/// Pointer to active music ADSR table (`$C84F–$C850`, confirmed via Clean Sweep & Fortress of Narzod).
pub const VEC_ADSR_TABLE: u16 = 0xC84F;
/// Pointer to active music twang table (`$C851–$C852`).
pub const VEC_MUSIC_TWANG: u16 = 0xC851;
/// Active music stream pointer (`$C853–$C854`).
pub const VEC_MUSIC_PTR: u16 = 0xC853;
/// Explosion channel/tone bitmask (`$C853`) and music channel counter (`$C855`).
pub const VEC_MUSIC_CHAN: u16 = 0xC855;
/// Music active flag (`$C856`: `0` = stopped, `1` = start, `$80` = playing).
pub const VEC_MUSIC_FLAG: u16 = 0xC856;
/// Current music note remaining frames (`$C857`).
pub const VEC_DURATION: u16 = 0xC857;
/// Explosion parameter copies (`$C858..=$C85B`, confirmed via Armor Attack & Star Castle).
pub const VEC_EXPL_1: u16 = 0xC858;
/// Three per-channel ADSR envelope timers (`$C85E..=$C860`).
pub const VEC_ADSR_TIMERS: u16 = 0xC85E;
/// Three 16-bit channel frequencies (`$C861..=$C866`).
pub const VEC_MUSIC_FREQ: u16 = 0xC861;
/// Explosion trigger flag (`$C867`: bit 7 = init new explosion).
pub const VEC_EXPL_FLAG: u16 = 0xC867;
/// Explosion active channels byte (`$C854`).
pub const VEC_EXPL_CHANS: u16 = 0xC854;
/// Explosion countdown timer (`$C877`: `0` = finished).
pub const VEC_EXPL_TIMER: u16 = 0xC877;
/// Selected player count (`$C879`, 1 or 2).
pub const VEC_NUM_PLAYERS: u16 = 0xC879;
/// Selected game number (`$C87A`, 1..=max).
pub const VEC_NUM_GAME: u16 = 0xC87A;
/// Pointer to 3-byte PRNG seed (`$C87B–$C87C`, default `$C87D`).
pub const VEC_SEED_PTR: u16 = 0xC87B;
/// Default 3-byte PRNG state (`$C87D–$C87F`).
pub const VEC_RANDOM_SEED: u16 = 0xC87D;
/// Default top of hardware stack (`S = $CBEA`).
pub const VEC_DEFAULT_STK: u16 = 0xCBEA;
/// 6-digit ASCII high score buffer + `$80` terminator (`$CBEB..=$CBF1`).
pub const VEC_HIGH_SCORE: u16 = 0xCBEB;
/// RAM interrupt jump stubs (`$CBF2`, `$CBF5`, `$CBF8`, `$CBFB`).
pub const VEC_SWI3_VEC: u16 = 0xCBF2;
/// FIRQ RAM jump stub (`$CBF5`).
pub const VEC_FIRQ_VEC: u16 = 0xCBF5;
/// IRQ RAM jump stub (`$CBF8`).
pub const VEC_IRQ_VEC: u16 = 0xCBF8;
/// SWI / NMI RAM jump stub (`$CBFB`).
pub const VEC_SWI_VEC: u16 = 0xCBFB;
/// Warm/cold boot marker (`$CBFE–$CBFF`; `$7321` = warm).
pub const VEC_COLD_FLAG: u16 = 0xCBFE;

/// No-cartridge / built-in idle loop address inside `$E000–$EFFF`.
const NO_CART_LOOP: u16 = 0xE000;
/// Interactive `Select_Game` per-frame loop trap address inside `$E000–$EFFF`.
const SELECT_GAME_LOOP: u16 = 0xE008;

/// Public built-in music header addresses that cartridges commonly point to in their `$000B` field
/// or pass directly to `Init_Music_chk` (e.g., `$FF7A` in Clean Sweep, `$FD69` in Berzerk).
const MUSIC_HEADERS: [u16; 14] = [
    0xFD0D, 0xFD1D, 0xFD69, 0xFD81, 0xFDD3, 0xFE38, 0xFE76, 0xFEC6, 0xFEF8, 0xFF26, 0xFF44, 0xFF62,
    0xFF7A, 0xFF8F,
];

/// Build the 8 KiB clean-room EXEC ROM image (`$E000–$FFFF`).
///
/// Populates hardware interrupt vectors, clean-room mathematical trig and 12-TET frequency tables,
/// and original open-source music headers at public documented addresses. Unused code space is
/// filled with `RTS` (`0x39`) so any unexpected jump safely returns if untrapped.
#[must_use]
pub fn build_exec_rom() -> Box<[u8; 8192]> {
    let mut rom = Box::new([0x39u8; 8192]); // RTS fill

    let put = |rom: &mut [u8; 8192], addr: u16, bytes: &[u8]| {
        let off = usize::from(addr - 0xE000);
        rom[off..off + bytes.len()].copy_from_slice(bytes);
    };

    // $E000: No-cartridge minimal idle loop (trapped in built-in mode to draw an emuforge screen).
    put(&mut rom, NO_CART_LOOP, &[0x20, 0xFE]);
    // $E008: Interactive Select_Game per-frame loop (trapped in built-in mode).
    put(&mut rom, SELECT_GAME_LOOP, &[0x20, 0xFE]);

    // $FC6D: 16-byte quarter-wave sine magnitude table (pure math: round(sin(i * pi/32) * 127))
    // and $FC7D: 16-byte quarter-wave cosine table.
    let mut sin_q = [0u8; 16];
    let mut cos_q = [0u8; 16];
    for i in 0..16 {
        let rad = (i as f64) * std::f64::consts::FRAC_PI_2 / 16.0;
        sin_q[i] = (rad.sin() * 127.0).round() as u8;
        cos_q[i] = (rad.cos() * 127.0).round() as u8;
    }
    put(&mut rom, 0xFC6D, &sin_q);
    put(&mut rom, 0xFC7D, &cos_q);

    // $FC8D: 64-entry 12-TET AY-3-8912 period table (128 bytes big-endian), starting at G2 (~98 Hz)
    // up 64 semitones: period = round(1_500_000 / (16 * freq)). Pure equal-temperament math.
    let mut freq_tbl = [0u8; 128];
    for semi in 0..64usize {
        // G2 is 26 semitones below A4 (440 Hz).
        let hz = 440.0 * 2.0f64.powf((semi as f64 - 26.0) / 12.0);
        let period = ((1_500_000.0 / (16.0 * hz)).round() as u16).clamp(1, 0x0FFF);
        let [hi, lo] = period.to_be_bytes();
        freq_tbl[semi * 2] = hi;
        freq_tbl[semi * 2 + 1] = lo;
    }
    put(&mut rom, 0xFC8D, &freq_tbl);

    // Clean-room ADSR envelope table at $FE00 (16 bytes, packed nibbles: attack/decay/sustain).
    let adsr_addr: u16 = 0xFE00;
    let adsr: [u8; 16] = [
        0xFF, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA, 0x99, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11,
        0x00,
    ];
    put(&mut rom, adsr_addr, &adsr);

    // Clean-room flat twang table at $FEB6 (8 signed bytes, zero vibrato).
    let twang_addr: u16 = 0xFEB6;
    put(&mut rom, twang_addr, &[0, 0, 0, 0, 0, 0, 0, 0]);

    // Original short open-source fanfare headers at the documented public music addresses so any
    // cartridge referencing $FD0D / $FD1D / etc. plays a clean brief chime and finishes normally.
    for (idx, &hdr) in MUSIC_HEADERS.iter().enumerate() {
        let base_note = 24u8 + ((idx as u8 * 2) % 12);
        let [ah, al] = adsr_addr.to_be_bytes();
        let [th, tl] = twang_addr.to_be_bytes();
        // Format: [adsr_hi, adsr_lo, twang_hi, twang_lo, (note, dur)..., note, 0x80 (end)]
        let melody =
            [ah, al, th, tl, base_note, 0x06, base_note + 4, 0x06, base_note + 7, 0x0A, 0x3F, 0x80];
        put(&mut rom, hdr, &melody);
    }

    // MC6809 hardware interrupt vectors ($FFF2-$FFFF) routed through standard Vectrex RAM vectors.
    put(&mut rom, 0xFFF2, &VEC_SWI3_VEC.to_be_bytes()); // SWI3
    put(&mut rom, 0xFFF4, &VEC_SWI3_VEC.to_be_bytes()); // SWI2
    put(&mut rom, 0xFFF6, &VEC_FIRQ_VEC.to_be_bytes()); // FIRQ
    put(&mut rom, 0xFFF8, &VEC_IRQ_VEC.to_be_bytes()); // IRQ
    put(&mut rom, 0xFFFA, &VEC_SWI_VEC.to_be_bytes()); // SWI
    put(&mut rom, 0xFFFC, &VEC_SWI_VEC.to_be_bytes()); // NMI
    put(&mut rom, 0xFFFE, &0xF000u16.to_be_bytes()); // RESET -> Cold_Start ($F000)

    rom
}

/// Original clean-room 5×7 ASCII + Vectrex symbol bitmap font (`0x20..=0x6F`, 80 glyphs × 7 rows).
///
/// Each byte encodes 7 horizontal pixels in bits `7..=1` (bit 0 = 0 for inter-character gap),
/// drawn from scratch for `Print_Str` and never derived from GCE's EXEC font.
/// `0x60..=0x6F` provide clean-room Vectrex special symbols (copyright, ship/life icons, blocks).
const FONT_5X7: [[u8; 7]; 80] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x20, 0x20, 0x20, 0x20, 0x20, 0x00, 0x20], // '!'
    [0x50, 0x50, 0x00, 0x00, 0x00, 0x00, 0x00], // '"'
    [0x50, 0xF8, 0x50, 0x50, 0xF8, 0x50, 0x00], // '#'
    [0x20, 0x78, 0xA0, 0x70, 0x28, 0xF0, 0x20], // '$'
    [0xC8, 0xC8, 0x10, 0x20, 0x40, 0x98, 0x98], // '%'
    [0x40, 0xA0, 0xA0, 0x40, 0xA8, 0x90, 0x68], // '&'
    [0x20, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00], // '\''
    [0x10, 0x20, 0x40, 0x40, 0x40, 0x20, 0x10], // '('
    [0x40, 0x20, 0x10, 0x10, 0x10, 0x20, 0x40], // ')'
    [0x20, 0xA8, 0x70, 0x20, 0x70, 0xA8, 0x20], // '*'
    [0x00, 0x20, 0x20, 0xF8, 0x20, 0x20, 0x00], // '+'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x40], // ','
    [0x00, 0x00, 0x00, 0xF8, 0x00, 0x00, 0x00], // '-'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x20], // '.'
    [0x08, 0x10, 0x10, 0x20, 0x40, 0x40, 0x80], // '/'
    [0x70, 0x88, 0x98, 0xA8, 0xC8, 0x88, 0x70], // '0'
    [0x20, 0x60, 0x20, 0x20, 0x20, 0x20, 0x70], // '1'
    [0x70, 0x88, 0x08, 0x30, 0x40, 0x80, 0xF8], // '2'
    [0xF0, 0x08, 0x08, 0x70, 0x08, 0x08, 0xF0], // '3'
    [0x10, 0x30, 0x50, 0x90, 0xF8, 0x10, 0x10], // '4'
    [0xF8, 0x80, 0xF0, 0x08, 0x08, 0x88, 0x70], // '5'
    [0x70, 0x80, 0xF0, 0x88, 0x88, 0x88, 0x70], // '6'
    [0xF8, 0x08, 0x10, 0x20, 0x40, 0x40, 0x40], // '7'
    [0x70, 0x88, 0x88, 0x70, 0x88, 0x88, 0x70], // '8'
    [0x70, 0x88, 0x88, 0x78, 0x08, 0x08, 0x70], // '9'
    [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x00], // ':'
    [0x00, 0x20, 0x20, 0x00, 0x20, 0x20, 0x40], // ';'
    [0x10, 0x20, 0x40, 0x80, 0x40, 0x20, 0x10], // '<'
    [0x00, 0x00, 0xF8, 0x00, 0xF8, 0x00, 0x00], // '='
    [0x40, 0x20, 0x10, 0x08, 0x10, 0x20, 0x40], // '>'
    [0x70, 0x88, 0x08, 0x30, 0x20, 0x00, 0x20], // '?'
    [0x70, 0x88, 0xA8, 0xB8, 0xB0, 0x80, 0x78], // '@'
    [0x70, 0x88, 0x88, 0xF8, 0x88, 0x88, 0x88], // 'A'
    [0xF0, 0x88, 0x88, 0xF0, 0x88, 0x88, 0xF0], // 'B'
    [0x70, 0x88, 0x80, 0x80, 0x80, 0x88, 0x70], // 'C'
    [0xE0, 0x90, 0x88, 0x88, 0x88, 0x90, 0xE0], // 'D'
    [0xF8, 0x80, 0x80, 0xF0, 0x80, 0x80, 0xF8], // 'E'
    [0xF8, 0x80, 0x80, 0xF0, 0x80, 0x80, 0x80], // 'F'
    [0x70, 0x88, 0x80, 0xB8, 0x88, 0x88, 0x78], // 'G'
    [0x88, 0x88, 0x88, 0xF8, 0x88, 0x88, 0x88], // 'H'
    [0x70, 0x20, 0x20, 0x20, 0x20, 0x20, 0x70], // 'I'
    [0x38, 0x10, 0x10, 0x10, 0x90, 0x90, 0x60], // 'J'
    [0x88, 0x90, 0xA0, 0xC0, 0xA0, 0x90, 0x88], // 'K'
    [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0xF8], // 'L'
    [0x88, 0xD8, 0xA8, 0xA8, 0x88, 0x88, 0x88], // 'M'
    [0x88, 0xC8, 0xA8, 0x98, 0x88, 0x88, 0x88], // 'N'
    [0x70, 0x88, 0x88, 0x88, 0x88, 0x88, 0x70], // 'O'
    [0xF0, 0x88, 0x88, 0xF0, 0x80, 0x80, 0x80], // 'P'
    [0x70, 0x88, 0x88, 0x88, 0xA8, 0x90, 0x68], // 'Q'
    [0xF0, 0x88, 0x88, 0xF0, 0xA0, 0x90, 0x88], // 'R'
    [0x78, 0x80, 0x80, 0x70, 0x08, 0x08, 0xF0], // 'S'
    [0xF8, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20], // 'T'
    [0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x70], // 'U'
    [0x88, 0x88, 0x88, 0x88, 0x88, 0x50, 0x20], // 'V'
    [0x88, 0x88, 0x88, 0xA8, 0xA8, 0xD8, 0x88], // 'W'
    [0x88, 0x88, 0x50, 0x20, 0x50, 0x88, 0x88], // 'X'
    [0x88, 0x88, 0x50, 0x20, 0x20, 0x20, 0x20], // 'Y'
    [0xF8, 0x08, 0x10, 0x20, 0x40, 0x80, 0xF8], // 'Z'
    [0x70, 0x40, 0x40, 0x40, 0x40, 0x40, 0x70], // '['
    [0x80, 0x40, 0x40, 0x20, 0x10, 0x10, 0x08], // '\\'
    [0x70, 0x10, 0x10, 0x10, 0x10, 0x10, 0x70], // ']'
    [0x20, 0x50, 0x88, 0x00, 0x00, 0x00, 0x00], // '^'
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF8], // '_'
    [0xF8, 0xF8, 0xF8, 0xF8, 0xF8, 0xF8, 0xF8], // 0x60 solid block
    [0x20, 0x70, 0x70, 0xF8, 0xF8, 0x88, 0x00], // 0x61 ship icon
    [0x70, 0x88, 0x88, 0x88, 0x88, 0x88, 0x70], // 0x62 circle
    [0xF8, 0x88, 0x88, 0x88, 0x88, 0x88, 0xF8], // 0x63 box
    [0x20, 0x50, 0x88, 0x50, 0x20, 0x00, 0x00], // 0x64 diamond
    [0xF8, 0xF8, 0xF8, 0x00, 0x00, 0x00, 0x00], // 0x65 upper bar
    [0x00, 0x00, 0x00, 0x00, 0xF8, 0xF8, 0xF8], // 0x66 lower bar
    [0x70, 0x88, 0xB8, 0xA0, 0xB8, 0x88, 0x70], // 0x67 copyright (©)
    [0x20, 0x20, 0x70, 0x70, 0xF8, 0xA8, 0x88], // 0x68 player ship (up)
    [0x70, 0xA8, 0xF8, 0x70, 0x20, 0x50, 0x88], // 0x69 player figure (Spike / lives)
    [0x20, 0x70, 0xF8, 0x20, 0x20, 0x20, 0x00], // 0x6A up arrow
    [0x20, 0x20, 0x20, 0x20, 0xF8, 0x70, 0x20], // 0x6B down arrow
    [0x20, 0x60, 0xF8, 0x60, 0x20, 0x00, 0x00], // 0x6C left arrow
    [0x20, 0x30, 0xF8, 0x30, 0x20, 0x00, 0x00], // 0x6D right arrow
    [0x20, 0x70, 0xF8, 0x70, 0x20, 0x00, 0x00], // 0x6E star / fuel
    [0xF8, 0x88, 0xA8, 0x88, 0xF8, 0x00, 0x00], // 0x6F target
];

/// Returns `true` if `pc` is handled by our built-in EXEC replacement, executing the routine and
/// returning the E-clock cycles consumed.
pub fn try_exec_trap(console: &mut Console) -> Option<u32> {
    if console.has_external_exec() {
        return None;
    }
    let pc = console.cpu.pc;
    if pc < 0xE000 {
        return None;
    }

    // Catch up peripherals before executing any EXEC routine.
    console.sync_peripherals();

    let cycles = match pc {
        // ---- No-cartridge screen & interactive Select_Game loop ----
        NO_CART_LOOP => exec_no_cart_frame(console),
        SELECT_GAME_LOOP => select_game_frame(console),

        // ---- Boot & Initialization ----
        0xF000 => exec_cold_start(console),
        0xF06C => exec_warm_start(console),
        0xF14C => {
            init_via(console);
            rts(console);
            48
        }
        0xF164 => {
            init_os_ram(console);
            rts(console);
            120
        }
        0xF18B => {
            // Init_OS calls Init_OS_RAM first, then Init_VIA (leaves DP = $D0).
            init_os_ram(console);
            init_via(console);
            rts(console);
            160
        }
        0xF192 => exec_wait_recal(console),
        0xF1A2 => {
            set_refresh(console);
            rts(console);
            24
        }
        0xF1AA => {
            console.cpu.a = 0xD0;
            console.cpu.dp = 0xD0;
            set_nz_a(console, 0xD0);
            rts(console);
            13
        }
        0xF1AF => {
            console.cpu.a = 0xC8;
            console.cpu.dp = 0xC8;
            set_nz_a(console, 0xC8);
            rts(console);
            13
        }

        // ---- Controllers (Buttons & Joysticks) ----
        0xF1B4 => {
            // Read_Btns_Mask: A bit = 1 selects edge-triggered transitions; 0 selects live state.
            let mask = console.cpu.a;
            read_btns(console, mask);
            rts(console);
            90
        }
        0xF1BA => {
            // Read_Btns: all 8 buttons edge-triggered (mask = $FF).
            read_btns(console, 0xFF);
            rts(console);
            90
        }
        0xF1F5 => {
            read_joysticks(console, true);
            rts(console);
            320
        }
        0xF1F8 => {
            read_joysticks(console, false);
            rts(console);
            220
        }

        // ---- Sound & Music ----
        0xF256 => {
            // Sound_Byte: A = reg, B = data; updates Vec_Snd_Shadow and PSG
            let (reg, val) = (console.cpu.a, console.cpu.b);
            sound_byte(console, reg, val, true);
            rts(console);
            45
        }
        0xF259 => {
            // Sound_Byte_x: A = reg, B = data, X = shadow base
            let (reg, val, base) = (console.cpu.a, console.cpu.b, console.cpu.x);
            if reg < 14 {
                write_mem(console, base.wrapping_add(u16::from(reg)), val);
            }
            sound_byte_raw(console, reg, val);
            rts(console);
            45
        }
        0xF25B => {
            let (reg, val) = (console.cpu.a, console.cpu.b);
            sound_byte_raw(console, reg, val);
            rts(console);
            40
        }
        0xF272 => {
            clear_sound(console);
            rts(console);
            200
        }
        0xF27D => {
            // Sound_Bytes: U points to (reg, val) pairs terminated by reg < 0
            sound_bytes(console, VEC_SND_SHADOW);
            rts(console);
            120
        }
        0xF284 => {
            let base = console.cpu.x;
            sound_bytes(console, base);
            rts(console);
            120
        }
        0xF289 => {
            do_sound(console, VEC_SND_SHADOW);
            rts(console);
            260
        }
        0xF28C => {
            let base = console.cpu.x;
            do_sound(console, base);
            rts(console);
            260
        }
        0xF533 => {
            // Init_Music_Buf: clear $C83F..=$C84C (14 bytes), set mixer byte ($C845) = $3F
            for i in 0..14u16 {
                write_ram(console, VEC_MUSIC_WORK + i, 0);
            }
            write_ram(console, VEC_MUSIC_WORK + 6, 0x3F);
            rts(console);
            60
        }
        0xF687 => {
            init_music_chk(console);
            rts(console);
            140
        }
        0xF68D => {
            // Init_Music (unconditional start from U)
            write_ram(console, VEC_MUSIC_FLAG, 1);
            init_music_chk(console);
            rts(console);
            140
        }
        0xF692 => {
            // Init_Music_dft: continue already-started music
            let flag = read_ram(console, VEC_MUSIC_FLAG);
            if flag != 0 {
                step_music(console);
            }
            rts(console);
            120
        }
        0xF92E => {
            explosion_snd(console);
            rts(console);
            120
        }

        // ---- Intensity ----
        0xF29D => {
            set_intensity(console, 0x1F);
            rts(console);
            28
        }
        0xF2A1 => {
            set_intensity(console, 0x3F);
            rts(console);
            28
        }
        0xF2A5 => {
            set_intensity(console, 0x5F);
            rts(console);
            28
        }
        0xF2A9 => {
            set_intensity(console, 0x7F);
            rts(console);
            28
        }
        0xF2AB => {
            let z = console.cpu.a;
            set_intensity(console, z);
            rts(console);
            24
        }

        // ---- Dots ----
        0xF2BE => {
            // Dot_ix_b: B = intensity, X -> (y, x) (does not call Check0Ref)
            let z = console.cpu.b;
            set_intensity(console, z);
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = dot_d(console, y_val, x_val);
            rts(console);
            c + 24
        }
        0xF2C1 => {
            // Dot_ix: X -> (y, x) (confirmed via Star Castle: does not zero beam)
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = dot_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF2C3 => {
            // Dot_d: A = y, B = x (confirmed via Heads-Up: does not zero beam)
            let (y_val, x_val) = (console.cpu.a as i8, console.cpu.b as i8);
            let c = dot_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF2C5 => {
            // Dot_here: draw dot at current beam position (confirmed via Cosmic Chasm: no zero)
            let c = dot_here(console);
            rts(console);
            c
        }
        0xF2D5 => {
            // Dot_List: X -> list of (y, x), count - 1 in Vec_Misc_Count ($C823), then Reset0Ref
            // Confirmed via Armor Attack & Space Wars ($F2D5: unconditionally resets beam to (0,0)).
            let count = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let c = dot_list(console, count);
            write_ram(console, VEC_MISC_COUNT, 0);
            reset0ref(console);
            rts(console);
            c
        }
        0xF2DE => {
            // Dot_List_Reset: X -> (mode, y, x) list terminated by mode == 0? Actually count in
            // Vec_Misc_Count or terminated by 0x01; reset0ref after.
            let mut total = 20u32;
            loop {
                let x = console.cpu.x;
                let y_val = read_mem(console, x) as i8;
                let x_val = read_mem(console, x.wrapping_add(1)) as i8;
                console.cpu.x = x.wrapping_add(2);
                total += dot_d(console, y_val, x_val);
                let next = read_mem(console, console.cpu.x) as i8;
                if next > 0 {
                    break;
                }
                console.cpu.x = console.cpu.x.wrapping_add(1);
                if total > 15_000 {
                    break;
                }
            }
            reset0ref(console);
            rts(console);
            total
        }

        // ---- Zero / Ref / Move ----
        0xF2E6 => {
            // Recalibrate: zero integrators and leave $FF calibration scale in T1L_lo.
            // Confirmed via WebWars ($F192/$F2E6: D004 = $FF).
            set_t1_scale(console, 0xFF);
            reset0ref(console);
            rts(console);
            60
        }
        0xF2F2 => {
            // Moveto_x_7F: X -> (y_hi, y_lo, x_hi, x_lo) 16-bit fixed-point pair, scale = $7F.
            // Reads Y from 0,X and X from 2,X (does not advance X).
            // Confirmed via Armor Attack (jeep struct at $CA06: Y_hi=$CA06, Y_lo=$CA07, X_hi=$CA08).
            set_t1_scale(console, 0x7F);
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(2)) as i8;
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF2FC => {
            // Moveto_d_7F: A = y, B = x, scale = $7F
            set_t1_scale(console, 0x7F);
            let (y_val, x_val) = (console.cpu.a as i8, console.cpu.b as i8);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF308 => {
            // Moveto_ix_FF: X -> (y, x), scale = $FF
            set_t1_scale(console, 0xFF);
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF30C => {
            // Moveto_ix_7F: X -> (y, x), scale = $7F
            set_t1_scale(console, 0x7F);
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF30E => {
            // Moveto_ix_b: B = scale, X -> (y, x)
            let scale = console.cpu.b;
            set_t1_scale(console, scale);
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF310 => {
            // Moveto_ix: X -> (y, x)
            let x = console.cpu.x;
            let y_val = read_mem(console, x) as i8;
            let x_val = read_mem(console, x.wrapping_add(1)) as i8;
            console.cpu.x = x.wrapping_add(2);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF312 => {
            // Moveto_d: A = y, B = x
            let (y_val, x_val) = (console.cpu.a as i8, console.cpu.b as i8);
            let c = moveto_d(console, y_val, x_val);
            rts(console);
            c
        }
        0xF34A => {
            // Reset0Int: sets DP = $D0 and zeros integrators.
            console.cpu.dp = 0xD0;
            reset0ref(console);
            rts(console);
            30
        }
        0xF34F => {
            // Check0Ref
            if read_ram(console, VEC_0REF_ENABLE) != 0 {
                reset0ref(console);
            }
            rts(console);
            24
        }
        0xF354 => {
            // Reset0Ref
            reset0ref(console);
            rts(console);
            32
        }
        0xF35B => {
            // Reset_Pen
            reset0ref(console);
            rts(console);
            28
        }
        0xF36B => {
            // Reset0Ref_D0
            console.cpu.dp = 0xD0;
            reset0ref(console);
            rts(console);
            34
        }

        // ---- Raster Text Printing ----
        0xF373 => {
            // Print_Str_hwyx: U -> (height, width, y, x, ascii..., $80)
            let u = console.cpu.u;
            let h = read_mem(console, u);
            let w = read_mem(console, u.wrapping_add(1));
            let y = read_mem(console, u.wrapping_add(2)) as i8;
            let x = read_mem(console, u.wrapping_add(3)) as i8;
            write_ram(console, VEC_TEXT_HEIGHT, h);
            write_ram(console, VEC_TEXT_WIDTH, w);
            console.cpu.u = u.wrapping_add(4);
            let c = print_str_d(console, y, x);
            rts(console);
            c
        }
        0xF378 => {
            // Print_Str_yx: U -> (y, x, ascii..., $80)
            let u = console.cpu.u;
            let y = read_mem(console, u) as i8;
            let x = read_mem(console, u.wrapping_add(1)) as i8;
            console.cpu.u = u.wrapping_add(2);
            let c = print_str_d(console, y, x);
            rts(console);
            c
        }
        0xF37A => {
            // Print_Str_d: A = y, B = x, U -> (ascii..., $80)
            let (y, x) = (console.cpu.a as i8, console.cpu.b as i8);
            let c = print_str_d(console, y, x);
            rts(console);
            c
        }
        0xF385 => {
            // Print_List_hw: U -> list of (h, w, y, x, str..., $80) terminated by $00
            let c = print_list(console, true);
            rts(console);
            c
        }
        0xF38A | 0xF38C => {
            // Print_List / Print_List_chk: U -> list of (y, x, str..., $80) terminated by $00
            let c = print_list(console, false);
            rts(console);
            c
        }
        0xF391 => {
            // Print_Ships_x: A = ship char, B = count, X -> (y, x)
            let (ch, cnt, ptr) = (console.cpu.a, console.cpu.b, console.cpu.x);
            let y = read_mem(console, ptr) as i8;
            let x = read_mem(console, ptr.wrapping_add(1)) as i8;
            let c = print_ships(console, ch, cnt, y, x);
            rts(console);
            c
        }
        0xF393 => {
            // Print_Ships: A = ship char, B = count, X = (y << 8 | x)
            let (ch, cnt, yx) = (console.cpu.a, console.cpu.b, console.cpu.x);
            let y = (yx >> 8) as i8;
            let x = (yx & 0xFF) as i8;
            let c = print_ships(console, ch, cnt, y, x);
            rts(console);
            c
        }
        0xF495 => {
            // Print_Str: U -> (ascii..., $80) at current beam position, then Reset0Ref
            // Confirmed via Blitz! & Clean Sweep ($F495: PCR=$CC, beam=(0,0) after call).
            let c = print_str_here(console);
            reset0ref(console);
            rts(console);
            c
        }

        // ---- Vector Lists (Move + Draw) ----
        0xF3AD => {
            // Mov_Draw_VLc_a: X -> (count-1, move_y, move_x, draw_y, draw_x, ...)
            let x = console.cpu.x;
            let cnt = read_mem(console, x);
            console.cpu.x = x.wrapping_add(1);
            let c = mov_draw_vl(console, usize::from(cnt));
            check0ref(console);
            rts(console);
            c
        }
        0xF3B1 => {
            // Mov_Draw_VL_b: B = scale, count-1 in Vec_Misc_Count
            let scale = console.cpu.b;
            set_t1_scale(console, scale);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT));
            let c = mov_draw_vl(console, cnt);
            check0ref(console);
            rts(console);
            c
        }
        0xF3B5 => {
            // Mov_Draw_VLcs: X -> (count-1, scale, y0, x0, ...)
            let x = console.cpu.x;
            let cnt = read_mem(console, x);
            let scale = read_mem(console, x.wrapping_add(1));
            console.cpu.x = x.wrapping_add(2);
            set_t1_scale(console, scale);
            let c = mov_draw_vl(console, usize::from(cnt));
            check0ref(console);
            rts(console);
            c
        }
        0xF3B7 => {
            // Mov_Draw_VL_ab: A = count-1, B = scale
            let (cnt, scale) = (console.cpu.a, console.cpu.b);
            set_t1_scale(console, scale);
            let c = mov_draw_vl(console, usize::from(cnt));
            check0ref(console);
            rts(console);
            c
        }
        0xF3B9 => {
            // Mov_Draw_VL_a: A = count-1
            let cnt = console.cpu.a;
            let c = mov_draw_vl(console, usize::from(cnt));
            check0ref(console);
            rts(console);
            c
        }
        0xF3BC => {
            // Mov_Draw_VL: count-1 in Vec_Misc_Count (cleared to 0 on exit)
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT));
            let c = mov_draw_vl(console, cnt);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3BE => {
            // Mov_Draw_VL_d: A = move_y, B = move_x, then draw Vec_Misc_Count vectors from X
            let (my, mx) = (console.cpu.a as i8, console.cpu.b as i8);
            let mut total = moveto_d(console, my, mx);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT));
            total += draw_vl(console, cnt, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            total
        }

        // ---- Vector Lists (Draw only) ----
        0xF3CE => {
            // Draw_VLc: X -> (count-1, y0, x0, ...)
            let x = console.cpu.x;
            let cnt = read_mem(console, x);
            console.cpu.x = x.wrapping_add(1);
            let c = draw_vl(console, usize::from(cnt) + 1, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3D2 => {
            // Draw_VL_b: B = scale, count-1 in Vec_Misc_Count
            let scale = console.cpu.b;
            set_t1_scale(console, scale);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let c = draw_vl(console, cnt, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3D6 => {
            // Draw_VLcs: X -> (count-1, scale, y0, x0, ...)
            let x = console.cpu.x;
            let cnt = read_mem(console, x);
            let scale = read_mem(console, x.wrapping_add(1));
            console.cpu.x = x.wrapping_add(2);
            set_t1_scale(console, scale);
            let c = draw_vl(console, usize::from(cnt) + 1, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3D8 => {
            // Draw_VL_ab: A = count-1, B = scale
            let (cnt, scale) = (console.cpu.a, console.cpu.b);
            set_t1_scale(console, scale);
            let c = draw_vl(console, usize::from(cnt) + 1, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3DA => {
            // Draw_VL_a: A = count-1
            let cnt = console.cpu.a;
            let c = draw_vl(console, usize::from(cnt) + 1, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3DD => {
            // Draw_VL: count-1 in Vec_Misc_Count
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let c = draw_vl(console, cnt, 0xFF);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF3DF => {
            // Draw_Line_d: A = dy, B = dx; draws line, advances X by 2, then Check0Ref.
            // Confirmed via Bedlam, Cosmic Chasm, HyperChase, Polar Rescue ($F3DF).
            let (dy, dx) = (console.cpu.a as i8, console.cpu.b as i8);
            let c = draw_line_d(console, dy, dx, 0xFF);
            console.cpu.x = console.cpu.x.wrapping_add(2);
            check0ref(console);
            rts(console);
            c
        }

        // ---- Patterned & Mode Vector Lists (Draw_VLp / Draw_Pat_VL / Draw_VL_mode) ----
        0xF404 => {
            // Draw_VLp_FF: scale = $FF
            set_t1_scale(console, 0xFF);
            let c = draw_vlp(console);
            check0ref(console);
            rts(console);
            c
        }
        0xF408 => {
            // Draw_VLp_7F: scale = $7F
            set_t1_scale(console, 0x7F);
            let c = draw_vlp(console);
            check0ref(console);
            rts(console);
            c
        }
        0xF40C => {
            // Draw_VLp_scale: first byte at X is scale, then Draw_VLp
            let x = console.cpu.x;
            let scale = read_mem(console, x);
            console.cpu.x = x.wrapping_add(1);
            set_t1_scale(console, scale);
            let c = draw_vlp(console);
            check0ref(console);
            rts(console);
            c
        }
        0xF40E => {
            // Draw_VLp_b: B = scale, then Draw_VLp
            let scale = console.cpu.b;
            set_t1_scale(console, scale);
            let c = draw_vlp(console);
            check0ref(console);
            rts(console);
            c
        }
        0xF410 => {
            // Draw_VLp: X -> (pattern, y, x) triples; pattern > 0 terminates, 0 = move, <0 = draw
            let c = draw_vlp(console);
            check0ref(console);
            rts(console);
            c
        }
        0xF433 => {
            // Draw_Pat_VL_a: A = count-1, pattern in Vec_Pattern
            let cnt = console.cpu.a;
            let pat = read_ram(console, VEC_PATTERN);
            let c = draw_vl(console, usize::from(cnt) + 1, pat);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF437 => {
            // Draw_Pat_VL: count-1 in Vec_Misc_Count, pattern in Vec_Pattern, then Check0Ref
            // Confirmed via Armor Attack ($F437: PCR=$CC, beam=(0,0) after call).
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let pat = read_ram(console, VEC_PATTERN);
            let c = draw_vl(console, cnt, pat);
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            c
        }
        0xF439 => {
            // Draw_Pat_VL_d: A = dy, B = dx, then remaining Vec_Misc_Count vectors with Vec_Pattern
            let (dy, dx) = (console.cpu.a as i8, console.cpu.b as i8);
            let pat = read_ram(console, VEC_PATTERN);
            let mut total = draw_line_d(console, dy, dx, pat);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT));
            if cnt > 0 {
                total += draw_vl(console, cnt, pat);
            }
            write_ram(console, VEC_MISC_COUNT, 0);
            check0ref(console);
            rts(console);
            total
        }
        0xF46E => {
            // Draw_VL_mode: X -> (mode, y, x) triples; mode == 1 terminates, 0 = move, <0 = draw, 2 = dot
            let c = draw_vl_mode(console);
            check0ref(console);
            rts(console);
            c
        }

        // ---- Random, Memory, Counters, Delays, Bitmasks ----
        0xF511 => {
            // Random_3: 3-iteration LFSR random -> A
            let v = prng_step(console, 3);
            console.cpu.a = v;
            set_nz_a(console, v);
            rts(console);
            36
        }
        0xF517 => {
            // Random: 1-iteration LFSR random -> A
            let v = prng_step(console, 1);
            console.cpu.a = v;
            set_nz_a(console, v);
            rts(console);
            24
        }
        0xF53F => {
            // Clear_x_b: clear B bytes starting at X (B=0 -> 256); leaves A = $FF, B = $FF.
            // Confirmed via Bedlam, Berzerk, HyperChase ($F53F).
            let count = if console.cpu.b == 0 { 256 } else { usize::from(console.cpu.b) };
            clear_mem(console, console.cpu.x, count, 0x00);
            console.cpu.a = 0xFF;
            console.cpu.b = 0xFF;
            rts(console);
            12 + count as u32 * 4
        }
        0xF542 => {
            // Clear_C8_RAM: clear $C800..=$C8FF
            clear_mem(console, 0xC800, 256, 0x00);
            console.cpu.a = 0xFF;
            console.cpu.b = 0xFF;
            rts(console);
            1024
        }
        0xF545 => {
            // Clear_x_256: clear 256 bytes at X
            clear_mem(console, console.cpu.x, 256, 0x00);
            console.cpu.a = 0xFF;
            console.cpu.b = 0xFF;
            rts(console);
            1024
        }
        0xF548 => {
            // Clear_x_d: clear D bytes at X; leaves A = $FF, B = $FF.
            // Confirmed via HyperChase ($F548).
            let count = usize::from(console.cpu.d());
            clear_mem(console, console.cpu.x, count, 0x00);
            console.cpu.a = 0xFF;
            console.cpu.b = 0xFF;
            rts(console);
            12 + count as u32 * 4
        }
        0xF550 => {
            // Clear_x_b_80: fill B+1 bytes at X with $80
            let count = usize::from(console.cpu.b) + 1;
            clear_mem(console, console.cpu.x, count, 0x80);
            rts(console);
            12 + count as u32 * 4
        }
        0xF552 => {
            // Clear_x_b_a: fill B+1 bytes at X with A (confirmed via Bedlam/Cosmic Chasm/Star Castle).
            let count = usize::from(console.cpu.b) + 1;
            let fill = console.cpu.a;
            clear_mem(console, console.cpu.x, count, fill);
            console.cpu.b = 0;
            rts(console);
            12 + count as u32 * 4
        }
        0xF55A => {
            // Dec_3_Counters: decrement 3 non-zero bytes starting at $C82E
            dec_counters(console, VEC_COUNTERS, 3);
            console.cpu.b = 0xFF;
            rts(console);
            30
        }
        0xF563 => {
            // Dec_Counters: decrement B+1 non-zero counters starting at X (confirmed via WebWars).
            let n = usize::from(console.cpu.b) + 1;
            dec_counters(console, console.cpu.x, n.min(16));
            console.cpu.b = 0xFF;
            rts(console);
            14 + n as u32 * 8
        }
        0xF56D => {
            rts(console);
            30
        }
        0xF571 => {
            rts(console);
            25
        }
        0xF575 => {
            rts(console);
            20
        }
        0xF579 => {
            rts(console);
            12
        }
        0xF57A => {
            let b = u32::from(console.cpu.b);
            console.cpu.b = 0xFF;
            rts(console);
            10 + b * 5
        }
        0xF57D => {
            rts(console);
            5
        }
        0xF57E => {
            // Bitmask_a: A = 1 << (A & 7)
            let v = 1u8 << (console.cpu.a & 7);
            console.cpu.a = v;
            set_nz_a(console, v);
            rts(console);
            16
        }
        0xF584 => {
            // Abs_a_b: A = |A as i8|, B = |B as i8| (clamping -128 -> 127 per Vectrex EXEC)
            console.cpu.a = abs_i8(console.cpu.a as i8);
            console.cpu.b = abs_i8(console.cpu.b as i8);
            set_nz_a(console, console.cpu.b);
            rts(console);
            20
        }
        0xF58B => {
            // Abs_b: B = |B as i8|
            console.cpu.b = abs_i8(console.cpu.b as i8);
            set_nz_a(console, console.cpu.b);
            rts(console);
            14
        }
        0xF67F => {
            // Move_Mem_a_1: copy A+1 bytes from U to X
            let n = usize::from(console.cpu.a) + 1;
            move_mem(console, console.cpu.u, console.cpu.x, n);
            rts(console);
            12 + n as u32 * 6
        }
        0xF683 => {
            // Move_Mem_a: copy A bytes from U to X; leaves A = $FF.
            // Confirmed via Bedlam, Berzerk, HyperChase, Fortress of Narzod ($F683).
            let n = usize::from(console.cpu.a);
            move_mem(console, console.cpu.u, console.cpu.x, n);
            console.cpu.a = 0xFF;
            rts(console);
            12 + n as u32 * 6
        }

        // ---- Trig, Rotation & Vector Math ----
        0xF593 => {
            // Rise_Run_Angle: A = dy, B = dx -> returns angle (0..=63) in A and B, stores Vec_Angle
            let (dy, dx) = (console.cpu.a as i8, console.cpu.b as i8);
            let ang = rise_run_angle(dy, dx);
            console.cpu.a = ang;
            console.cpu.b = ang;
            write_ram(console, VEC_ANGLE, ang);
            set_nz_a(console, ang);
            rts(console);
            80
        }
        0xF5D9 => {
            // Get_Rise_Idx: A = angle (0..=63) -> returns cos(angle) as (A=mag, B=flags), X=$FC6D.
            // Confirmed via 3D Crazy Coaster & WebWars ($F5D9 A=$00 -> B=$01).
            let a = console.cpu.a;
            let (mag, flags) = encode_trig(cos_256(a));
            console.cpu.a = mag;
            console.cpu.b = flags;
            console.cpu.x = 0xFC6D;
            set_nz_a(console, flags);
            rts(console);
            31
        }
        0xF5DB => {
            // Get_Run_Idx: A = angle (0..=63) -> returns sin(angle) as (A=mag, B=flags), X=$FC6D.
            // Confirmed via 3D Crazy Coaster & WebWars ($F5DB A=$00 -> A=$00, B=$00, X=$FC6D).
            let a = console.cpu.a;
            let (mag, flags) = encode_trig(sin_256(a));
            console.cpu.a = mag;
            console.cpu.b = flags;
            console.cpu.x = 0xFC6D;
            set_nz_a(console, flags);
            rts(console);
            27
        }
        0xF5EF => {
            // Get_Rise_Run: Vec_Angle -> sets Vec_Run_Index ($C837-$C838) = sin,
            // Vec_Rise_Index ($C839-$C83A) = cos in (mag, flags) format.
            // Confirmed via Bedlam ($00 -> C83A=$01) & Polar Rescue ($20 -> C838=$80, C83A=$81).
            let ang = read_ram(console, VEC_ANGLE);
            let (smag, sflg) = encode_trig(sin_256(ang));
            let (cmag, cflg) = encode_trig(cos_256(ang));
            write_ram(console, VEC_RUN_INDEX, smag);
            write_ram(console, VEC_RUN_INDEX + 1, sflg);
            write_ram(console, VEC_RISE_INDEX, cmag);
            write_ram(console, VEC_RISE_INDEX + 1, cflg);
            console.cpu.a = cmag;
            console.cpu.b = cflg;
            rts(console);
            106
        }
        0xF5FF => {
            // Rise_Run_Len: A = velocity/length, B = angle -> shifts angle by -16 ($10), stores
            // Vec_Angle, Vec_Run_Index, Vec_Rise_Index, Vec_RiseRun_Len, returns A = rise (y), B = run (x).
            // Confirmed via Armor Attack & Star Castle ($F5FF).
            let len = console.cpu.a;
            let ang = console.cpu.b.wrapping_sub(16);
            write_ram(console, VEC_ANGLE, ang);
            let (rise, run) = rise_run_compute(console, len, ang);
            console.cpu.a = rise as u8;
            console.cpu.b = run as u8;
            rts(console);
            240
        }
        0xF601 | 0xF603 => {
            // Rise_Run_Y ($F601) / Rise_Run_X ($F603): A = velocity/length, B = angle -> stores
            // Vec_Angle = B, Vec_Run_Index, Vec_Rise_Index, Vec_RiseRun_Len, returns A = rise (y), B = run (x).
            // Confirmed via Polar Rescue, Rip Off, Star Castle ($F601).
            let len = console.cpu.a;
            let ang = console.cpu.b;
            write_ram(console, VEC_ANGLE, ang);
            let (rise, run) = rise_run_compute(console, len, ang);
            console.cpu.a = rise as u8;
            console.cpu.b = run as u8;
            rts(console);
            240
        }
        0xF610 => {
            // Rot_VL_ab: A = angle, B = count-1, X -> (y, x) pairs, U -> dst
            let ang = console.cpu.a;
            let cnt = usize::from(console.cpu.b) + 1;
            write_ram(console, VEC_ANGLE, ang);
            let c = rot_vl_pairs(console, ang, cnt);
            console.cpu.b = 0;
            rts(console);
            c
        }
        0xF613 => {
            // Rot_VL_Diff: A = angle, B = count-1, X -> (y, x) pairs, U -> dst
            // Confirmed via Star Trek ($F613 B=$08 -> X += 18, U += 18).
            let ang = console.cpu.a;
            let cnt = usize::from(console.cpu.b) + 1;
            write_ram(console, VEC_ANGLE, ang);
            let c = rot_vl_pairs(console, ang, cnt);
            console.cpu.b = 0;
            rts(console);
            c
        }
        0xF616 => {
            // Rot_VL: angle in Vec_Angle, count-1 in Vec_Misc_Count, X -> src, U -> dst
            let ang = read_ram(console, VEC_ANGLE);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let c = rot_vl_pairs(console, ang, cnt);
            write_ram(console, VEC_MISC_COUNT, 0);
            rts(console);
            c
        }
        0xF61F => {
            // Rot_VL_Mode_a: A = angle, X -> mode-packet (mode, y, x) list, U -> dst
            // Confirmed via Armor Attack ($F61F A=$01 -> X += 28, U += 28).
            let ang = console.cpu.a;
            write_ram(console, VEC_ANGLE, ang);
            let c = rot_vl_mode(console, ang);
            console.cpu.b = 0;
            rts(console);
            c
        }
        0xF62B => {
            // Rot_VL_Mode: mid-routine entry point after PSHS DP; angle in Vec_Angle, X -> src, U -> dst.
            // Pops saved DP then returns (PULS DP, PC). Confirmed via 3D Crazy Coaster ($F62B).
            let ang = read_ram(console, VEC_ANGLE);
            let c = rot_vl_mode(console, ang);
            console.cpu.a = 0x01;
            console.cpu.b = 0x01;
            let saved_dp = pop8(console);
            console.cpu.dp = saved_dp;
            rts(console);
            c
        }
        0xF637 => {
            // Rot_VL_dft: mid-routine entry point after PSHS DP; rotate Vec_Misc_Count+1 pairs from X to U.
            // Pops saved DP then returns (PULS DP, PC). Confirmed via Bedlam ($F637).
            let ang = read_ram(console, VEC_ANGLE);
            let cnt = usize::from(read_ram(console, VEC_MISC_COUNT)) + 1;
            let c = rot_vl_pairs(console, ang, cnt);
            write_ram(console, VEC_MISC_COUNT, 0);
            console.cpu.a = 0;
            let saved_dp = pop8(console);
            console.cpu.dp = saved_dp;
            rts(console);
            c
        }
        0xF65B => {
            // Xform_Run_a: A = value -> stores Vec_RiseRun_Len ($C83B), returns A = value * Vec_Run_Index,
            // B = Vec_RiseRun_Tmp ($C83C) = flags XOR (0xFF if value < 0 else 0x00).
            // Confirmed via Polar Rescue & WebWars ($F65B).
            let val = console.cpu.a;
            write_ram(console, VEC_RISERUN_LEN, val);
            let mag = read_ram(console, VEC_RUN_INDEX);
            let flags = read_ram(console, VEC_RUN_INDEX + 1);
            let out_b = if (val as i8) < 0 { !flags } else { flags };
            write_ram(console, VEC_RISERUN_TMP, out_b);
            let res = mul_trig_256(val as i8, decode_trig(mag, flags));
            console.cpu.a = res as u8;
            console.cpu.b = out_b;
            set_nz_a(console, res as u8);
            rts(console);
            55
        }
        0xF65D => {
            // Xform_Run: Vec_RiseRun_Len * Vec_Run_Index -> A
            let val = read_ram(console, VEC_RISERUN_LEN);
            let mag = read_ram(console, VEC_RUN_INDEX);
            let flags = read_ram(console, VEC_RUN_INDEX + 1);
            let out_b = if (val as i8) < 0 { !flags } else { flags };
            write_ram(console, VEC_RISERUN_TMP, out_b);
            let res = mul_trig_256(val as i8, decode_trig(mag, flags));
            console.cpu.a = res as u8;
            console.cpu.b = out_b;
            set_nz_a(console, res as u8);
            rts(console);
            48
        }
        0xF661 => {
            // Xform_Rise_a: A = value -> stores Vec_RiseRun_Len ($C83B), returns A = value * Vec_Rise_Index,
            // B = Vec_RiseRun_Tmp ($C83C) = flags XOR (0xFF if value < 0 else 0x00).
            // Confirmed via Polar Rescue & WebWars ($F661).
            let val = console.cpu.a;
            write_ram(console, VEC_RISERUN_LEN, val);
            let mag = read_ram(console, VEC_RISE_INDEX);
            let flags = read_ram(console, VEC_RISE_INDEX + 1);
            let out_b = if (val as i8) < 0 { !flags } else { flags };
            write_ram(console, VEC_RISERUN_TMP, out_b);
            let res = mul_trig_256(val as i8, decode_trig(mag, flags));
            console.cpu.a = res as u8;
            console.cpu.b = out_b;
            set_nz_a(console, res as u8);
            rts(console);
            44
        }
        0xF663 => {
            // Xform_Rise: Vec_RiseRun_Len * Vec_Rise_Index -> A
            let val = read_ram(console, VEC_RISERUN_LEN);
            let mag = read_ram(console, VEC_RISE_INDEX);
            let flags = read_ram(console, VEC_RISE_INDEX + 1);
            let out_b = if (val as i8) < 0 { !flags } else { flags };
            write_ram(console, VEC_RISERUN_TMP, out_b);
            let res = mul_trig_256(val as i8, decode_trig(mag, flags));
            console.cpu.a = res as u8;
            console.cpu.b = out_b;
            set_nz_a(console, res as u8);
            rts(console);
            40
        }

        // ---- Game Option Select, Score & Collision ----
        0xF7A9 => {
            // Select_Game: A = max players (0..=2), B = max game number (0..=N).
            // Enters our interactive per-frame Select_Game loop until Button 4 (Start) is pressed,
            // returning with DP = $C8 (required by HyperChase, Berzerk, etc.).
            select_game_enter(console, console.cpu.a, console.cpu.b)
        }
        0xF84F => {
            // Clear_Score: X -> 6-byte ASCII score + $80; leaves A = '0' ($30), B = $80.
            // Confirmed via 3D Mine Storm & StarHawk ($F84F).
            clear_score(console, console.cpu.x);
            console.cpu.a = b'0';
            console.cpu.b = 0x80;
            set_nz_a(console, b'0');
            rts(console);
            33
        }
        0xF85E => {
            // Add_Score_a: A = 2-digit BCD byte (00..99), X -> 6-byte ASCII score
            let add = bcd_to_u32(u16::from(console.cpu.a));
            add_score(console, console.cpu.x, add);
            rts(console);
            64
        }
        0xF87C => {
            // Add_Score_d: D = 4-digit BCD word (0000..9999), X -> 6-byte ASCII score
            // Confirmed via Scramble ($F87C D=$0010 -> adds 10, not 16).
            let add = bcd_to_u32(console.cpu.d());
            add_score(console, console.cpu.x, add);
            rts(console);
            80
        }
        0xF8B7 => {
            // Strip_Zeros: X -> score string, B = length; replace leading '0' with ' '
            strip_zeros(console, console.cpu.x, usize::from(console.cpu.b));
            rts(console);
            40
        }
        0xF8C7 => {
            // Compare_Score: X -> score1, U -> score2 -> A = 0 eq, 1 X>U, 2 U>X
            let res = compare_score(console, console.cpu.x, console.cpu.u);
            console.cpu.a = res;
            set_nz_a(console, res);
            rts(console);
            50
        }
        0xF8D8 => {
            // New_High_Score: X -> player score, U -> high score (copy if X > U)
            if compare_score(console, console.cpu.x, console.cpu.u) == 1 {
                move_mem(console, console.cpu.x, console.cpu.u, 6);
            }
            rts(console);
            60
        }
        0xF8E5 | 0xF8F3 | 0xF8FF => {
            // Obj_Hit / Obj_Will_Hit / Obj_Will_Hit_u:
            // A = half-height, B = half-width, X = (y1, x1), Y = (y2, x2)
            // Sets C=1 if |y1 - y2| <= A and |x1 - x2| <= B, else C=0; sets Z if x1 == x2 on hit.
            // Confirmed via StarHawk ($F8FF A=0E B=0E X=0000 Y=0D00 -> CC=$55 with Z=1, C=1).
            let hh = i32::from(console.cpu.a);
            let hw = i32::from(console.cpu.b);
            let y1 = i32::from((console.cpu.x >> 8) as i8);
            let x1 = i32::from((console.cpu.x & 0xFF) as i8);
            let y2 = i32::from((console.cpu.y >> 8) as i8);
            let x2 = i32::from((console.cpu.y & 0xFF) as i8);
            let dy = (y1 - y2).abs();
            let dx = (x1 - x2).abs();
            let hit = dy <= hh && dx <= hw;
            console.cpu.cc &=
                !(vex_m6809::cc::C | vex_m6809::cc::Z | vex_m6809::cc::N | vex_m6809::cc::V);
            if hit {
                console.cpu.cc |= vex_m6809::cc::C;
                if dx == 0 {
                    console.cpu.cc |= vex_m6809::cc::Z;
                }
            }
            rts(console);
            95
        }

        _ => return None,
    };

    console.cycle += u64::from(cycles);
    console.sync_peripherals();
    Some(cycles)
}

// ============================================================================
// Internal helpers
// ============================================================================

#[inline]
fn read_ram(console: &Console, addr: u16) -> u8 {
    console.ram[usize::from(addr & 0x03FF)]
}

#[inline]
fn write_ram(console: &mut Console, addr: u16, val: u8) {
    console.ram[usize::from(addr & 0x03FF)] = val;
}

#[inline]
fn read_ram16(console: &Console, addr: u16) -> u16 {
    let hi = read_ram(console, addr);
    let lo = read_ram(console, addr.wrapping_add(1));
    u16::from_be_bytes([hi, lo])
}

#[inline]
fn write_ram16(console: &mut Console, addr: u16, val: u16) {
    let [hi, lo] = val.to_be_bytes();
    write_ram(console, addr, hi);
    write_ram(console, addr.wrapping_add(1), lo);
}

#[inline]
fn read_mem(console: &Console, addr: u16) -> u8 {
    console.peek(addr)
}

#[inline]
fn read_mem16(console: &Console, addr: u16) -> u16 {
    let hi = read_mem(console, addr);
    let lo = read_mem(console, addr.wrapping_add(1));
    u16::from_be_bytes([hi, lo])
}

#[inline]
fn write_mem(console: &mut Console, addr: u16, val: u8) {
    if (0xC800..=0xCFFF).contains(&addr) {
        write_ram(console, addr, val);
    }
}

#[inline]
fn pop8(console: &mut Console) -> u8 {
    let v = read_mem(console, console.cpu.s);
    console.cpu.s = console.cpu.s.wrapping_add(1);
    v
}

#[inline]
fn rts(console: &mut Console) {
    let hi = read_mem(console, console.cpu.s);
    let lo = read_mem(console, console.cpu.s.wrapping_add(1));
    console.cpu.s = console.cpu.s.wrapping_add(2);
    console.cpu.pc = u16::from_be_bytes([hi, lo]);
}

#[inline]
fn set_nz_a(console: &mut Console, val: u8) {
    console.cpu.cc &= !(vex_m6809::cc::N | vex_m6809::cc::Z | vex_m6809::cc::V);
    if (val & 0x80) != 0 {
        console.cpu.cc |= vex_m6809::cc::N;
    }
    if val == 0 {
        console.cpu.cc |= vex_m6809::cc::Z;
    }
}

#[inline]
fn via_w(console: &mut Console, reg: u8, val: u8) {
    if console.via.write_touches_audio(reg, val) {
        console.sync_audio();
    }
    console.via.write(reg, val, &mut console.vector, &mut console.audio);
}

#[inline]
fn via_tick(console: &mut Console, cycles: u32) {
    console.via.tick(cycles, &mut console.vector);
    console.cycle += u64::from(cycles);
    console.synced_cycle = console.cycle;
}

// ---- Boot sequence ----

fn exec_cold_start(console: &mut Console) -> u32 {
    console.cpu.s = VEC_DEFAULT_STK;
    // Clear high score to "     0" + $80 on cold boot if cold flag != $7321.
    if read_ram16(console, VEC_COLD_FLAG) != 0x7321 {
        clear_score(console, VEC_HIGH_SCORE);
        write_ram16(console, VEC_COLD_FLAG, 0x7321);
    }
    exec_warm_start(console)
}

fn exec_warm_start(console: &mut Console) -> u32 {
    console.cpu.s = VEC_DEFAULT_STK;
    init_os_ram(console);
    init_via(console);
    // Warm-boot defaults expected by cartridges after EXEC title screen:
    // Note: Vec_0Ref_Enable ($C824) stays 0 from Init_OS_RAM (cartridges set it explicitly when needed).
    write_ram(console, VEC_TEXT_HEIGHT, (-8i8) as u8);
    write_ram(console, VEC_TEXT_WIDTH, 0x48);
    write_ram(console, VEC_NUM_PLAYERS, 1);
    write_ram(console, VEC_NUM_GAME, 1);
    clear_sound(console);

    // Install safe RTI stubs at RAM interrupt jump vectors ($CBF2..=$CBFD).
    for vec in [VEC_SWI3_VEC, VEC_FIRQ_VEC, VEC_IRQ_VEC, VEC_SWI_VEC] {
        write_ram(console, vec, 0x3B); // RTI
    }

    // Check for standard GCE cartridge header ("g GCE" at $0000).
    let has_gce = (0..5u16).all(|i| read_mem(console, i) == b"g GCE"[usize::from(i)]);
    if has_gce {
        // Parse past copyright ($80), 2-byte intro music pointer, and title string blocks ($00)
        // to locate the cartridge's executable entry point!
        let mut pos = 0u16;
        while pos < 0x100 && read_mem(console, pos) != 0x80 {
            pos += 1;
        }
        pos = pos.wrapping_add(1); // skip $80
        let music_ptr = read_mem16(console, pos);
        pos = pos.wrapping_add(2); // skip music ptr
        // Skip title blocks: each starts with non-zero height, then w, y, x, string..., $80.
        while pos < 0x200 {
            let h = read_mem(console, pos);
            if h == 0x00 {
                pos = pos.wrapping_add(1);
                break;
            }
            pos = pos.wrapping_add(4);
            while pos < 0x200 && read_mem(console, pos) != 0x80 {
                pos += 1;
            }
            pos = pos.wrapping_add(1);
        }

        // Prime music pointer in case the cartridge expects it, set DP = $D0, and jump to entry!
        write_ram16(console, VEC_MUSIC_PTR, music_ptr);
        console.cpu.dp = 0xD0;
        console.cpu.pc = pos;
        200
    } else {
        // No valid GCE cartridge header: enter our clean-room no-cartridge vector screen.
        console.cpu.dp = 0xD0;
        console.cpu.pc = NO_CART_LOOP;
        100
    }
}

/// Minimal emuforge vector screen displayed only when booted without a valid GCE cartridge header.
fn exec_no_cart_frame(console: &mut Console) -> u32 {
    set_intensity(console, 0x6F);
    reset0ref(console);
    write_ram(console, VEC_TEXT_HEIGHT, (-8i8) as u8);
    write_ram(console, VEC_TEXT_WIDTH, 0x48);
    // Draw "VEXEMU" centered on the CRT using our clean-room font.
    draw_string_slice(console, 12, -52, b"VEXEMU");
    reset0ref(console);
    draw_string_slice(console, -18, -76, b"NO CARTRIDGE");
    reset0ref(console);
    // Sleep the rest of the frame cleanly.
    let c = 25_000;
    via_tick(console, c);
    0
}

fn init_via(console: &mut Console) {
    console.cpu.dp = 0xD0;
    via_w(console, 0x2, 0xDF); // DDRB: all outputs except PB5 (comparator)
    via_w(console, 0x3, 0xFF); // DDRA: all outputs
    via_w(console, 0xB, 0x98); // ACR: T1 PB7 one-shot + SR Mode 6
    via_w(console, 0xC, 0xCC); // PCR: CA2=0 (ZERO), CB2=0 (BLANK)
    via_w(console, 0x0, 0x01); // ORB: MUX disabled
    via_w(console, 0x1, 0x00); // ORA: DAC = 0
    via_w(console, 0xE, 0x7F); // Disable all VIA IRQs
    set_t1_scale(console, 0x7F);
}

fn init_os_ram(console: &mut Console) {
    console.cpu.dp = 0xC8;
    // Clear $C800..=$C87A (leaves $C87B..=$C87F PRNG seed untouched, then increments $C87D).
    // Confirmed via Space Wars ($C87D -> 2) & Pole Position ($C87D -> 3).
    clear_mem(console, 0xC800, 0x7B, 0x00);
    write_ram16(console, VEC_SEED_PTR, VEC_RANDOM_SEED);
    let seed0 = read_ram(console, VEC_RANDOM_SEED).wrapping_add(1);
    write_ram(console, VEC_RANDOM_SEED, seed0);
    write_ram(console, VEC_JOY_MUX_1_X, 1);
    write_ram(console, VEC_JOY_MUX_1_X + 1, 3);
    write_ram(console, VEC_JOY_MUX_1_X + 2, 5);
    write_ram(console, VEC_JOY_MUX_1_X + 3, 7);
    write_ram(console, VEC_RFRSH, 0x30);
    write_ram(console, VEC_RFRSH + 1, 0x75);
    write_ram(console, VEC_DOT_DWELL, 0x05);
    set_refresh(console);
}

fn set_refresh(console: &mut Console) {
    let lo = read_ram(console, VEC_RFRSH);
    let hi = read_ram(console, VEC_RFRSH + 1);
    via_w(console, 0x8, lo);
    via_w(console, 0x9, hi);
}

fn exec_wait_recal(console: &mut Console) -> u32 {
    // Increment 16-bit Vec_Loop_Count ($C825)
    let cnt = read_ram16(console, VEC_LOOP_COUNT).wrapping_add(1);
    write_ram16(console, VEC_LOOP_COUNT, cnt);

    // Wait until Timer 2 expires (IFR bit 5), advancing VIA/audio cleanly in one step!
    if (console.via.ifr & irq_bit::T2) == 0 {
        let wait = u32::from(console.via.t2c) + 1;
        // Cap to one frame to prevent hanging if a cartridge never loaded T2.
        via_tick(console, wait.min(35_000));
    }

    // Reload T2 from Vec_Rfrsh ($C83D-$C83E), recalibrate ($FF scale), and zero integrators.
    // Confirmed via WebWars ($F192: D004 = $FF).
    set_refresh(console);
    set_t1_scale(console, 0xFF);
    console.cpu.dp = 0xD0;
    reset0ref(console);
    rts(console);
    40
}

// ---- Controllers ----

fn read_btns(console: &mut Console, mask: u8) {
    // Read active-LOW AY-3-8912 Port A (R14) -> invert to active-HIGH.
    // Confirmed via Armor Attack/Cosmic Chasm/Pole Position ($F1B4): a 1 bit in `mask` selects
    // rising-edge transitions (`raw & !prev`), while a 0 bit reports live held state (`raw`).
    let raw = !console.audio.psg_reg(14);
    let prev = read_ram(console, VEC_BTN_STATE);
    write_ram(console, VEC_PREV_BTNS, prev);
    write_ram(console, VEC_BTN_STATE, raw);
    let trans = raw & !(prev & mask);
    write_ram(console, VEC_BUTTONS, trans);
    console.cpu.a = trans;
    console.cpu.b = 0;
    console.cpu.x = VEC_JOY_RESLTN;
    for bit in 0..8u8 {
        // Vec_Button_1_1..Vec_Button_2_4 ($C812..=$C819) hold the masked bit value (1 << bit) or 0.
        // Confirmed via HyperChase ($F1B4: $C815 = $08 for Button 4).
        let val = trans & (1 << bit);
        write_ram(console, VEC_BUTTON_1_1 + u16::from(bit), val);
    }
    set_nz_a(console, trans);
}

fn read_joysticks(console: &mut Console, analog: bool) {
    let res = read_ram(console, VEC_JOY_RESLTN);
    for idx in 0..4u16 {
        let mux_val = read_ram(console, VEC_JOY_MUX_1_X + idx);
        if mux_val == 0 {
            continue;
        }
        // Standard Vectrex mux table uses 1=P1X(0), 3=P1Y(1), 5=P2X(2), 7=P2Y(3)
        let pot_ch = ((mux_val.saturating_sub(1)) >> 1) & 3;
        let pot = console.input.pot(pot_ch);
        let out = if analog {
            if res == 0 {
                pot
            } else {
                // Quantize according to resolution mask
                let mask = !(res.saturating_sub(1));
                ((pot as u8) & mask) as i8
            }
        } else if pot > 32 {
            // Confirmed via Armor Attack ($F1F8): Joy_Digital writes +$40 (+64) / -$40 (-64).
            0x40
        } else if pot < -32 {
            -0x40
        } else {
            0
        };
        write_ram(console, VEC_JOY_1_X + idx, out as u8);
    }
    console.cpu.dp = 0xD0;
}

// ---- Sound & Music ----

fn sound_byte_raw(console: &mut Console, reg: u8, val: u8) {
    console.sync_audio();
    // Latch register address then write data via AY-3-8912 bus.
    console.audio.latch_address(reg & 0x0F);
    console.audio.write_data(val);
}

fn sound_byte(console: &mut Console, reg: u8, val: u8, shadow: bool) {
    if shadow && reg < 14 {
        write_ram(console, VEC_SND_SHADOW + u16::from(reg), val);
    }
    sound_byte_raw(console, reg, val);
}

fn clear_sound(console: &mut Console) {
    for reg in 0..14u8 {
        let val = if reg == 7 { 0x3F } else { 0x00 };
        sound_byte(console, reg, val, true);
    }
}

fn sound_bytes(console: &mut Console, shadow_base: u16) {
    let mut u = console.cpu.u;
    for _ in 0..32 {
        let reg = read_mem(console, u);
        if (reg & 0x80) != 0 {
            break;
        }
        let val = read_mem(console, u.wrapping_add(1));
        u = u.wrapping_add(2);
        if reg < 14 {
            write_mem(console, shadow_base.wrapping_add(u16::from(reg)), val);
        }
        sound_byte_raw(console, reg, val);
    }
    console.cpu.u = u;
}

fn do_sound(console: &mut Console, shadow_base: u16) {
    // Write any changed bytes from Vec_Music_Work ($C83F..=$C84C, stored reverse R13..R0) to PSG.
    for reg in 0..14u8 {
        let work_val = read_ram(console, VEC_MUSIC_WORK + u16::from(13 - reg));
        let shad_addr = shadow_base.wrapping_add(u16::from(reg));
        if work_val != read_mem(console, shad_addr) {
            write_mem(console, shad_addr, work_val);
            sound_byte_raw(console, reg, work_val);
        }
    }
    console.cpu.a = 0xFF;
    console.cpu.x = shadow_base;
    console.cpu.u = VEC_MUSIC_WORK + 14;
}

fn init_music_chk(console: &mut Console) {
    let flag = read_ram(console, VEC_MUSIC_FLAG);
    if flag == 0 {
        return;
    }
    if (flag & 0x80) == 0 {
        // Positive flag (typically 1): start new music piece pointed to by U.
        let u = console.cpu.u;
        let adsr = read_mem16(console, u);
        let twang = read_mem16(console, u.wrapping_add(2));
        write_ram16(console, VEC_ADSR_TABLE, adsr);
        write_ram16(console, VEC_MUSIC_TWANG, twang);
        write_ram16(console, VEC_MUSIC_PTR, u.wrapping_add(4));
        write_ram(console, VEC_MUSIC_FLAG, 0x80);
        write_ram(console, VEC_DURATION, 1);
        write_ram(console, VEC_MUSIC_CHAN, 0);
        // Enable tone channels A, B, C in Vec_Music_Work mixer (R7 is at +6 = 13-7).
        write_ram(console, VEC_MUSIC_WORK + 6, 0x38);
    }
    step_music(console);
}

fn step_music(console: &mut Console) {
    let dur = read_ram(console, VEC_DURATION);
    if dur > 1 {
        write_ram(console, VEC_DURATION, dur - 1);
    } else {
        // Fetch next chord/note from Vec_Music_Ptr.
        let mut ptr = read_ram16(console, VEC_MUSIC_PTR);
        // Guard against any game pointing into unpopulated EXEC ROM (filled with $39 RTS).
        if ptr >= 0xE000
            && read_mem(console, ptr) == 0x39
            && read_mem(console, ptr.wrapping_add(1)) == 0x39
        {
            write_ram(console, VEC_MUSIC_FLAG, 0);
            for c in 0..3u8 {
                write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + c)), 0);
            }
            return;
        }
        let mut ch = 0u8;
        loop {
            let note_byte = read_mem(console, ptr);
            ptr = ptr.wrapping_add(1);
            let more_notes = (note_byte & 0x80) != 0;
            let note = note_byte & 0x3F;
            if ch < 3 {
                if note == 0x3F {
                    // Rest: silence channel
                    write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + ch)), 0);
                } else {
                    let freq_addr = 0xFC8Du16 + u16::from(note) * 2;
                    let period = read_mem16(console, freq_addr);
                    // R0/R1 = ch0 lo/hi, R2/R3 = ch1, R4/R5 = ch2
                    write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (ch * 2)), period as u8);
                    write_ram(
                        console,
                        VEC_MUSIC_WORK + u16::from(13 - (ch * 2 + 1)),
                        (period >> 8) as u8,
                    );
                    write_ram(console, VEC_ADSR_TIMERS + u16::from(ch), 0);
                    write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + ch)), 0x0C);
                }
                ch += 1;
            }
            if !more_notes || ch >= 3 {
                break;
            }
        }
        let next_dur = read_mem(console, ptr);
        ptr = ptr.wrapping_add(1);
        if (next_dur & 0x80) != 0 {
            // End of piece: stop music and silence channels.
            write_ram(console, VEC_MUSIC_FLAG, 0);
            for c in 0..3u8 {
                write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + c)), 0);
            }
            return;
        }
        write_ram(console, VEC_DURATION, next_dur & 0x3F);
        write_ram16(console, VEC_MUSIC_PTR, ptr);
    }

    // Step simple ADSR attenuation on active channels.
    let adsr_ptr = read_ram16(console, VEC_ADSR_TABLE);
    for c in 0..3u8 {
        let t = read_ram(console, VEC_ADSR_TIMERS + u16::from(c));
        let nibble_byte = read_mem(console, adsr_ptr.wrapping_add(u16::from(t >> 1)));
        let vol = if (t & 1) == 0 { nibble_byte >> 4 } else { nibble_byte & 0x0F };
        let cur_vol = read_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + c)));
        if cur_vol != 0 {
            write_ram(console, VEC_MUSIC_WORK + u16::from(13 - (8 + c)), vol);
        }
        if t < 31 {
            write_ram(console, VEC_ADSR_TIMERS + u16::from(c), t + 1);
        }
    }
}

fn explosion_snd(console: &mut Console) {
    let flag = read_ram(console, VEC_EXPL_FLAG);
    if (flag & 0x80) != 0 {
        // Initialize explosion from 4-byte block at U: (chans, noise_freq, vol, duration)
        // Stored at Vec_Expl_1..4 ($C858..=$C85B), confirmed via Armor Attack & Star Castle.
        let u = console.cpu.u;
        let p0 = read_mem(console, u);
        let p1 = read_mem(console, u.wrapping_add(1));
        let p2 = read_mem(console, u.wrapping_add(2));
        let p3 = read_mem(console, u.wrapping_add(3));
        write_ram(console, VEC_EXPL_1, p0);
        write_ram(console, VEC_EXPL_1 + 1, p1);
        write_ram(console, VEC_EXPL_1 + 2, p2);
        write_ram(console, VEC_EXPL_1 + 3, p3);
        write_ram(console, VEC_EXPL_CHANS, p0);
        write_ram(console, VEC_EXPL_FLAG, 0);
        write_ram(console, VEC_EXPL_TIMER, 0x7F);
    }

    let timer = read_ram(console, VEC_EXPL_TIMER);
    if timer == 0 {
        return;
    }
    let dec = (read_ram(console, VEC_EXPL_1 + 3) & 0x07).max(1);
    let next = timer.saturating_sub(dec);
    write_ram(console, VEC_EXPL_TIMER, next);

    let vol = (next >> 3) & 0x0F;
    let noise_period = (0x1F - (next >> 2)).clamp(1, 0x1F);
    // R6 = noise period (work index 7 = 13-6), R7 = mixer enabling noise on ch C, R10 = ch C vol.
    write_ram(console, VEC_MUSIC_WORK + 7, noise_period);
    let mut mixer = read_ram(console, VEC_MUSIC_WORK + 6);
    if next == 0 {
        mixer |= 0x20; // disable noise ch C
        write_ram(console, VEC_MUSIC_WORK + 3, 0);
    } else {
        mixer &= !0x20; // enable noise ch C
        write_ram(console, VEC_MUSIC_WORK + 3, vol);
    }
    write_ram(console, VEC_MUSIC_WORK + 6, mixer);
}

// ---- VIA-backed Vector & Raster Drawing ----

#[inline]
fn set_t1_scale(console: &mut Console, scale: u8) {
    via_w(console, 0x4, scale);
}

fn set_intensity(console: &mut Console, z: u8) {
    write_ram(console, VEC_BRIGHTNESS, z);
    via_w(console, 0x1, z); // ORA = Z
    via_w(console, 0x0, 0x04); // MUX enable, SEL = 2 (Z)
    via_w(console, 0x0, 0x05); // MUX hold (latch Z)
    via_w(console, 0x0, 0x01); // Restore ORB = $01 (MUX off, SEL = 0 for DEC/INC VIA_port_b)
}

fn check0ref(console: &mut Console) {
    if read_ram(console, VEC_0REF_ENABLE) != 0 {
        reset0ref(console);
    }
}

fn reset0ref(console: &mut Console) {
    via_w(console, 0xC, 0xCC); // CA2=0 (~ZERO), CB2=0 (BLANK)
    via_w(console, 0xA, 0x00); // SR = 0 (blanked)
    via_w(console, 0x1, 0x00); // DAC = 0
    via_w(console, 0x0, 0x02); // MUX on, SEL=1 (offset = 0; leaves Y S&H untouched)
    via_w(console, 0x0, 0x03); // MUX hold (latch offset = 0)
    via_w(console, 0x0, 0x01); // Restore ORB = $01 (MUX off, SEL = 0 for DEC/INC VIA_port_b)
    via_tick(console, 14);
}

fn moveto_d(console: &mut Console, y: i8, x: i8) -> u32 {
    let scale = (console.via.t1l & 0xFF) as u8;
    via_w(console, 0xC, 0xCE); // Release ~ZERO
    via_w(console, 0xA, 0x00); // Blank beam
    via_w(console, 0x1, y as u8);
    via_w(console, 0x0, 0x00); // MUX Y
    via_w(console, 0x0, 0x01); // Hold Y
    via_w(console, 0x1, x as u8);
    via_w(console, 0x5, 0x00); // Start T1 (PB7 = 0 -> ~RAMP active!)
    let dur = u32::from(scale) + 2;
    via_tick(console, dur);
    16
}

fn draw_line_d(console: &mut Console, dy: i8, dx: i8, pattern: u8) -> u32 {
    let scale = (console.via.t1l & 0xFF) as u8;
    via_w(console, 0xC, 0xCE); // Release ~ZERO
    via_w(console, 0x1, dy as u8);
    via_w(console, 0x0, 0x00); // MUX Y
    via_w(console, 0x0, 0x01); // Hold Y
    via_w(console, 0x1, dx as u8);
    via_w(console, 0xB, 0x98); // ACR: T1 PB7 ramp + SR Mode 6 (never clobber T2LL!)
    via_w(console, 0xA, pattern);
    via_w(console, 0x5, 0x00); // Start T1 ramp
    let mut rem = u32::from(scale) + 2;
    if pattern == 0xFF || pattern == 0x00 {
        via_tick(console, rem);
    } else {
        // Reload shift register every 16 E-cycles (8 bits × 2 cycles) for dashed/patterned vectors.
        while rem > 0 {
            let chunk = rem.min(16);
            via_tick(console, chunk);
            rem -= chunk;
            if rem > 0 {
                via_w(console, 0xA, pattern);
            }
        }
    }
    via_w(console, 0xA, 0x00); // Blank beam after vector completes
    16
}

fn dot_here(console: &mut Console) -> u32 {
    let dwell = u32::from(read_ram(console, VEC_DOT_DWELL)).max(6);
    via_w(console, 0xC, 0xCE);
    via_w(console, 0xA, 0xFF);
    via_tick(console, dwell);
    via_w(console, 0xA, 0x00);
    12
}

fn dot_d(console: &mut Console, y: i8, x: i8) -> u32 {
    let c1 = moveto_d(console, y, x);
    let c2 = dot_here(console);
    c1 + c2
}

fn dot_list(console: &mut Console, count: usize) -> u32 {
    let mut total = 12u32;
    for _ in 0..count {
        let ptr = console.cpu.x;
        let y = read_mem(console, ptr) as i8;
        let x = read_mem(console, ptr.wrapping_add(1)) as i8;
        console.cpu.x = ptr.wrapping_add(2);
        total += dot_d(console, y, x);
    }
    total
}

fn mov_draw_vl(console: &mut Console, draw_count: usize) -> u32 {
    let ptr = console.cpu.x;
    let my = read_mem(console, ptr) as i8;
    let mx = read_mem(console, ptr.wrapping_add(1)) as i8;
    console.cpu.x = ptr.wrapping_add(2);
    let mut total = moveto_d(console, my, mx);
    if draw_count > 0 {
        total += draw_vl(console, draw_count, 0xFF);
    }
    total
}

fn draw_vl(console: &mut Console, count: usize, pattern: u8) -> u32 {
    let mut total = 10u32;
    for _ in 0..count {
        let ptr = console.cpu.x;
        let dy = read_mem(console, ptr) as i8;
        let dx = read_mem(console, ptr.wrapping_add(1)) as i8;
        console.cpu.x = ptr.wrapping_add(2);
        total += draw_line_d(console, dy, dx, pattern);
    }
    total
}

fn draw_vlp(console: &mut Console) -> u32 {
    let mut total = 10u32;
    for _ in 0..256 {
        let ptr = console.cpu.x;
        let pat = read_mem(console, ptr);
        if (pat as i8) > 0 {
            // Positive pattern (typically $01) terminates list; X points at terminator.
            break;
        }
        let dy = read_mem(console, ptr.wrapping_add(1)) as i8;
        let dx = read_mem(console, ptr.wrapping_add(2)) as i8;
        console.cpu.x = ptr.wrapping_add(3);
        if pat == 0 {
            total += moveto_d(console, dy, dx);
        } else {
            total += draw_line_d(console, dy, dx, pat);
        }
    }
    total
}

fn draw_vl_mode(console: &mut Console) -> u32 {
    let mut total = 10u32;
    for _ in 0..256 {
        let ptr = console.cpu.x;
        let mode = read_mem(console, ptr);
        if mode == 1 {
            console.cpu.x = ptr.wrapping_add(1);
            break;
        }
        let dy = read_mem(console, ptr.wrapping_add(1)) as i8;
        let dx = read_mem(console, ptr.wrapping_add(2)) as i8;
        console.cpu.x = ptr.wrapping_add(3);
        match mode {
            0 => total += moveto_d(console, dy, dx),
            2 => total += dot_d(console, dy, dx),
            _ => total += draw_line_d(console, dy, dx, 0xFF),
        }
    }
    total
}

// ---- Raster Text Printing (Print_Str_d / Print_Str / Print_List / Print_Ships) ----

fn print_str_d(console: &mut Console, y: i8, x: i8) -> u32 {
    set_t1_scale(console, 0x7F);
    let c1 = moveto_d(console, y, x);
    let c2 = print_str_here(console);
    reset0ref(console);
    c1 + c2
}

fn print_str_here(console: &mut Console) -> u32 {
    let mut chars = [0u8; 64];
    let mut len = 0usize;
    let start_u = console.cpu.u;
    // Vec_Str_Ptr ($C82C-$C82D) holds the start of the string being printed.
    // Confirmed via Blitz!, Clean Sweep, and Spike ($F495 / $F37A).
    write_ram16(console, VEC_STR_PTR, start_u);
    let mut u = start_u;
    while len < chars.len() {
        let b = read_mem(console, u);
        u = u.wrapping_add(1);
        if (b & 0x80) != 0 {
            break;
        }
        chars[len] = b;
        len += 1;
    }
    console.cpu.u = u;
    rasterize_text_at_beam(console, &chars[..len])
}

fn draw_string_slice(console: &mut Console, y: i8, x: i8, text: &[u8]) {
    set_t1_scale(console, 0x7F);
    let _ = moveto_d(console, y, x);
    let _ = rasterize_text_at_beam(console, text);
}

fn rasterize_text_at_beam(console: &mut Console, text: &[u8]) -> u32 {
    if text.is_empty() {
        return 20;
    }
    let width = read_ram(console, VEC_TEXT_WIDTH) as i8;
    let height = read_ram(console, VEC_TEXT_HEIGHT) as i8;
    let x_vel = if width == 0 { 0x48i8 } else { width };
    // Row step down in integrator units: standard Vectrex height is negative (e.g. -8).
    let y_step = if height == 0 { -8i8 } else { height };

    let start_x = console.vector.x;
    let start_y = console.vector.y;
    let saved_t1l = console.via.t1l;

    // Drive VIA Shift Register Mode 6 across 7 raster rows just as the real Vectrex does!
    via_w(console, 0xB, 0x18); // ACR: SR Mode 6, manual PB7 (~RAMP controlled by ORB)
    via_w(console, 0xC, 0xCE); // Release ~ZERO

    for row in 0..7i32 {
        // Position beam at left edge of this raster row (scaled to match 7-row Vectrex text).
        console.vector.x = start_x;
        console.vector.y = start_y + i32::from(y_step) * row * 20;

        // Zero Y velocity, set X velocity = text width, pull PB7 LOW (~RAMP active).
        via_w(console, 0x1, 0x00);
        via_w(console, 0x0, 0x00); // MUX Y = 0
        via_w(console, 0x0, 0x01); // Hold Y
        via_w(console, 0x1, x_vel as u8);
        via_w(console, 0x0, 0x01); // PB7=0 (~RAMP ON!), PB0=1 (MUX hold)

        for &ch in text {
            let idx = usize::from(ch.clamp(0x20, 0x6F) - 0x20);
            let bits = FONT_5X7[idx][row as usize];
            via_w(console, 0xA, bits);
            // 8 bits × 2 E-cycles/bit = 16 cycles + 2 cycles inter-character spacing.
            via_tick(console, 18);
        }

        // Blank beam and turn ~RAMP OFF (PB7=1) at end of row.
        via_w(console, 0xA, 0x00);
        via_w(console, 0x0, 0x81);
    }

    // Restore standard ACR and T1 latch.
    via_w(console, 0xB, 0x98);
    console.via.t1l = saved_t1l;
    console.vector.x = start_x;
    console.vector.y = start_y;
    40
}

fn print_list(console: &mut Console, has_hw: bool) -> u32 {
    let mut total = 20u32;
    for _ in 0..32 {
        let u = console.cpu.u;
        let first = read_mem(console, u);
        if first == 0 {
            console.cpu.u = u.wrapping_add(1);
            break;
        }
        if has_hw {
            let h = first;
            let w = read_mem(console, u.wrapping_add(1));
            let y = read_mem(console, u.wrapping_add(2)) as i8;
            let x = read_mem(console, u.wrapping_add(3)) as i8;
            write_ram(console, VEC_TEXT_HEIGHT, h);
            write_ram(console, VEC_TEXT_WIDTH, w);
            console.cpu.u = u.wrapping_add(4);
            total += print_str_d(console, y, x);
        } else {
            let y = first as i8;
            let x = read_mem(console, u.wrapping_add(1)) as i8;
            console.cpu.u = u.wrapping_add(2);
            total += print_str_d(console, y, x);
        }
    }
    total
}

fn print_ships(console: &mut Console, ch: u8, count: u8, y: i8, x: i8) -> u32 {
    if count == 0 {
        return 20;
    }
    let mut buf = [0u8; 16];
    let n = usize::from(count.min(9));
    if count <= 5 {
        for b in buf.iter_mut().take(n) {
            *b = ch;
        }
        draw_string_slice(console, y, x, &buf[..n]);
    } else {
        buf[0] = ch;
        buf[1] = b' ';
        buf[2] = b'0' + (count / 10).min(9);
        buf[3] = b'0' + (count % 10);
        draw_string_slice(console, y, x, &buf[..4]);
    }
    reset0ref(console);
    40
}

// ---- Math, PRNG, Rotation, Scores, Select_Game ----

fn prng_step(console: &mut Console, iters: usize) -> u8 {
    let ptr = read_ram16(console, VEC_SEED_PTR);
    let mut s0 = read_mem(console, ptr);
    let mut s1 = read_mem(console, ptr.wrapping_add(1));
    let mut s2 = read_mem(console, ptr.wrapping_add(2));
    if (s0 | s1 | s2) == 0 {
        s0 = 0x5A;
        s1 = 0xA5;
        s2 = 0x3C;
    }
    for _ in 0..iters {
        let fb = ((s0 >> 7) ^ (s0 >> 4) ^ (s2 >> 1)) & 1;
        let c1 = s1 >> 7;
        let c2 = s2 >> 7;
        s0 = (s0 << 1) | c1;
        s1 = (s1 << 1) | c2;
        s2 = (s2 << 1) | fb;
    }
    write_mem(console, ptr, s0);
    write_mem(console, ptr.wrapping_add(1), s1);
    write_mem(console, ptr.wrapping_add(2), s2);
    s0
}

fn clear_mem(console: &mut Console, start: u16, count: usize, fill: u8) {
    for i in 0..count {
        write_mem(console, start.wrapping_add(i as u16), fill);
    }
}

fn move_mem(console: &mut Console, src: u16, dst: u16, count: usize) {
    for i in 0..count {
        let b = read_mem(console, src.wrapping_add(i as u16));
        write_mem(console, dst.wrapping_add(i as u16), b);
    }
}

fn dec_counters(console: &mut Console, base: u16, count: usize) {
    for i in 0..count {
        let addr = base.wrapping_add(i as u16);
        let v = read_mem(console, addr);
        if v > 0 {
            write_mem(console, addr, v - 1);
        }
    }
}

#[inline]
const fn abs_i8(v: i8) -> u8 {
    if v == i8::MIN { 127 } else { v.unsigned_abs() }
}

#[inline]
fn sin_256(angle: u8) -> i32 {
    let rad = f64::from(angle & 63) * std::f64::consts::TAU / 64.0;
    (rad.sin() * 256.0).round() as i32
}

#[inline]
fn cos_256(angle: u8) -> i32 {
    sin_256(angle.wrapping_add(16))
}

#[inline]
fn encode_trig(v: i32) -> (u8, u8) {
    let neg = if v < 0 { 0x80u8 } else { 0u8 };
    let mag = v.unsigned_abs();
    if mag >= 256 { (0, neg | 1) } else { (mag as u8, neg) }
}

#[inline]
fn decode_trig(mag: u8, flags: u8) -> i32 {
    let m = if (flags & 1) != 0 { 256 } else { i32::from(mag) };
    if (flags & 0x80) != 0 { -m } else { m }
}

#[inline]
fn mul_trig_256(val: i8, trig: i32) -> i8 {
    let prod = i32::from(val) * trig;
    let rounded = if prod >= 0 { (prod + 128) >> 8 } else { -((-prod + 128) >> 8) };
    rounded.clamp(-128, 127) as i8
}

fn rise_run_compute(console: &mut Console, len: u8, ang: u8) -> (i8, i8) {
    let s = sin_256(ang);
    let c = cos_256(ang);
    let (smag, sflg) = encode_trig(s);
    let (cmag, cflg) = encode_trig(c);
    write_ram(console, VEC_RUN_INDEX, smag);
    write_ram(console, VEC_RUN_INDEX + 1, sflg);
    write_ram(console, VEC_RISE_INDEX, cmag);
    write_ram(console, VEC_RISE_INDEX + 1, cflg);
    write_ram(console, VEC_RISERUN_LEN, len);
    write_ram(console, VEC_RISERUN_TMP, sflg);
    let rise = mul_trig_256(len as i8, c);
    let run = mul_trig_256(len as i8, -s);
    (rise, run)
}

fn rise_run_angle(dy: i8, dx: i8) -> u8 {
    let rad = f64::from(dy).atan2(f64::from(dx));
    let mut ang = (rad * 64.0 / std::f64::consts::TAU).round() as i32;
    ang = ang.rem_euclid(64);
    ang as u8
}

#[inline]
fn rotate_xy(y: i8, x: i8, sin: i32, cos: i32) -> (i8, i8) {
    let yi = i32::from(y);
    let xi = i32::from(x);
    let py = yi * cos + xi * sin;
    let px = xi * cos - yi * sin;
    let ry = if py >= 0 { (py + 128) >> 8 } else { -((-py + 128) >> 8) };
    let rx = if px >= 0 { (px + 128) >> 8 } else { -((-px + 128) >> 8) };
    (ry.clamp(-128, 127) as i8, rx.clamp(-128, 127) as i8)
}

fn rot_vl_pairs(console: &mut Console, angle: u8, count: usize) -> u32 {
    let sin = sin_256(angle);
    let cos = cos_256(angle);
    let (smag, sflg) = encode_trig(sin);
    let (cmag, cflg) = encode_trig(cos);
    write_ram(console, VEC_RUN_INDEX, smag);
    write_ram(console, VEC_RUN_INDEX + 1, sflg);
    write_ram(console, VEC_RISE_INDEX, cmag);
    write_ram(console, VEC_RISE_INDEX + 1, cflg);
    let mut src = console.cpu.x;
    let mut dst = console.cpu.u;
    for _ in 0..count {
        let y = read_mem(console, src) as i8;
        let x = read_mem(console, src.wrapping_add(1)) as i8;
        src = src.wrapping_add(2);
        let (ry, rx) = rotate_xy(y, x, sin, cos);
        write_mem(console, dst, ry as u8);
        write_mem(console, dst.wrapping_add(1), rx as u8);
        dst = dst.wrapping_add(2);
    }
    console.cpu.x = src;
    console.cpu.u = dst;
    24 + count as u32 * 36
}

fn rot_vl_mode(console: &mut Console, angle: u8) -> u32 {
    let sin = sin_256(angle);
    let cos = cos_256(angle);
    let (smag, sflg) = encode_trig(sin);
    let (cmag, cflg) = encode_trig(cos);
    write_ram(console, VEC_RUN_INDEX, smag);
    write_ram(console, VEC_RUN_INDEX + 1, sflg);
    write_ram(console, VEC_RISE_INDEX, cmag);
    write_ram(console, VEC_RISE_INDEX + 1, cflg);
    let mut src = console.cpu.x;
    let mut dst = console.cpu.u;
    let mut count = 0u32;
    for _ in 0..256 {
        let mode = read_mem(console, src);
        write_mem(console, dst, mode);
        src = src.wrapping_add(1);
        dst = dst.wrapping_add(1);
        if (mode as i8) > 0 {
            break;
        }
        let y = read_mem(console, src) as i8;
        let x = read_mem(console, src.wrapping_add(1)) as i8;
        src = src.wrapping_add(2);
        let (ry, rx) = rotate_xy(y, x, sin, cos);
        write_mem(console, dst, ry as u8);
        write_mem(console, dst.wrapping_add(1), rx as u8);
        dst = dst.wrapping_add(2);
        count += 1;
    }
    console.cpu.x = src;
    console.cpu.u = dst;
    24 + count * 40
}

fn select_game_enter(console: &mut Console, max_players: u8, max_games: u8) -> u32 {
    write_ram(console, VEC_ADSR_TABLE, max_players); // $C84F = Vec_Max_Players
    write_ram(console, VEC_ADSR_TABLE + 1, max_games); // $C850 = Vec_Max_Games
    let p = if max_players == 0 { 0 } else { 1 };
    let g = if max_games == 0 { 0 } else { 1 };
    write_ram(console, VEC_NUM_PLAYERS, p);
    write_ram(console, VEC_NUM_GAME, g);
    clear_sound(console);
    // Sync previous button state so a button already held before Select_Game doesn't skip it,
    // except when no options exist (both max == 0).
    let raw = !console.audio.psg_reg(14);
    if max_players == 0 && max_games == 0 {
        console.cpu.dp = 0xC8;
        rts(console);
        return 40;
    }
    write_ram(console, VEC_BTN_STATE, raw);
    write_ram(console, VEC_PREV_BTNS, raw);
    console.cpu.pc = SELECT_GAME_LOOP;
    select_game_frame(console)
}

fn select_game_frame(console: &mut Console) -> u32 {
    // Advance one 50 Hz refresh cycle via Timer 2 so Select_Game runs at real 50 Hz frame rate.
    let cnt = read_ram16(console, VEC_LOOP_COUNT).wrapping_add(1);
    write_ram16(console, VEC_LOOP_COUNT, cnt);
    if (console.via.ifr & irq_bit::T2) == 0 {
        let wait = u32::from(console.via.t2c) + 1;
        via_tick(console, wait.min(35_000));
    }
    set_refresh(console);
    set_t1_scale(console, 0x7F);
    reset0ref(console);

    let max_players = read_ram(console, VEC_ADSR_TABLE);
    let max_games = read_ram(console, VEC_ADSR_TABLE + 1);
    read_btns(console, 0xFF);
    let pressed = read_ram(console, VEC_BUTTONS);
    let live = read_ram(console, VEC_BTN_STATE);

    let mut p =
        if max_players == 0 { 0 } else { read_ram(console, VEC_NUM_PLAYERS).clamp(1, max_players) };
    let mut g =
        if max_games == 0 { 0 } else { read_ram(console, VEC_NUM_GAME).clamp(1, max_games) };

    if (pressed & 0x01) != 0 && max_players > 1 {
        p = if p >= max_players { 1 } else { p + 1 };
    }
    if (pressed & 0x02) != 0 && max_games > 1 {
        g = if g >= max_games { 1 } else { g + 1 };
    }
    write_ram(console, VEC_NUM_PLAYERS, p);
    write_ram(console, VEC_NUM_GAME, g);

    // Draw PLAYER N / GAME M menu using our clean-room font.
    write_ram(console, VEC_TEXT_HEIGHT, (-8i8) as u8);
    write_ram(console, VEC_TEXT_WIDTH, 0x48);
    set_intensity(console, 0x6F);
    reset0ref(console);
    if max_players > 0 {
        let label = [b'P', b'L', b'A', b'Y', b'E', b'R', b' ', b'0' + (p % 10)];
        draw_string_slice(console, 32, -52, &label);
        reset0ref(console);
    }
    if max_games > 0 {
        let g_label = [b'G', b'A', b'M', b'E', b' ', b'0' + (g % 10)];
        draw_string_slice(console, -16, -40, &g_label);
        reset0ref(console);
    }

    // Button 4 (or Start) starts the game and returns to the cartridge with DP = $C8.
    if (pressed & 0x08) != 0 || (live & 0x08) != 0 {
        clear_sound(console);
        console.cpu.dp = 0xC8;
        rts(console);
    }
    40
}

#[inline]
const fn bcd_to_u32(bcd: u16) -> u32 {
    let d3 = ((bcd >> 12) & 0x0F) as u32;
    let d2 = ((bcd >> 8) & 0x0F) as u32;
    let d1 = ((bcd >> 4) & 0x0F) as u32;
    let d0 = (bcd & 0x0F) as u32;
    d3 * 1000 + d2 * 100 + d1 * 10 + d0
}

fn clear_score(console: &mut Console, addr: u16) {
    for i in 0..5u16 {
        write_mem(console, addr.wrapping_add(i), b' ');
    }
    write_mem(console, addr.wrapping_add(5), b'0');
    write_mem(console, addr.wrapping_add(6), 0x80);
}

fn add_score(console: &mut Console, addr: u16, add: u32) {
    let mut val = 0u32;
    for i in 0..6u16 {
        let ch = read_mem(console, addr.wrapping_add(i));
        let d = if ch.is_ascii_digit() { u32::from(ch - b'0') } else { 0 };
        val = val * 10 + d;
    }
    val = (val + add) % 1_000_000;
    let mut digits = [b'0'; 6];
    let mut rem = val;
    for i in (0..6).rev() {
        digits[i] = b'0' + (rem % 10) as u8;
        rem /= 10;
    }
    // Leading zero suppression (keep final '0')
    for d in digits.iter_mut().take(5) {
        if *d == b'0' {
            *d = b' ';
        } else {
            break;
        }
    }
    for (i, &b) in digits.iter().enumerate() {
        write_mem(console, addr.wrapping_add(i as u16), b);
    }
}

fn strip_zeros(console: &mut Console, addr: u16, len: usize) {
    let n = len.min(16);
    for i in 0..n.saturating_sub(1) {
        let a = addr.wrapping_add(i as u16);
        let b = read_mem(console, a);
        if b == b'0' {
            write_mem(console, a, b' ');
        } else if b != b' ' {
            break;
        }
    }
}

fn compare_score(console: &Console, a: u16, b: u16) -> u8 {
    for i in 0..6u16 {
        let ca = read_mem(console, a.wrapping_add(i));
        let cb = read_mem(console, b.wrapping_add(i));
        let da = if ca.is_ascii_digit() { ca - b'0' } else { 0 };
        let db = if cb.is_ascii_digit() { cb - b'0' } else { 0 };
        if da > db {
            return 1;
        }
        if db > da {
            return 2;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Input, Settings};

    #[test]
    fn clean_room_exec_boots_gce_cartridge_and_draws_via_exec_calls() {
        // Minimal valid GCE cartridge: header + Wait_Recal + Intensity_7F + Print_Str_d + loop.
        let mut rom = Vec::new();
        rom.extend_from_slice(b"g GCE 1982\x80\xFD\x0D");
        rom.extend_from_slice(&[0xF8, 0x48, 0x20, 0xD0]);
        rom.extend_from_slice(b"TEST\x80\x00");
        let entry = rom.len() as u16;
        // Main loop: JSR Wait_Recal ($F192); JSR Intensity_7F ($F2A9); LDD #$10E0; LDU #msg; JSR Print_Str_d ($F37A); BRA loop
        let msg_addr = entry + 18;
        rom.extend_from_slice(&[
            0xBD,
            0xF1,
            0x92, // JSR Wait_Recal
            0xBD,
            0xF2,
            0xA9, // JSR Intensity_7F
            0xCC,
            0x10,
            0xD0, // LDD #$10D0 (y=+16, x=-48)
            0xCE,
            (msg_addr >> 8) as u8,
            (msg_addr & 0xFF) as u8, // LDU #msg
            0xBD,
            0xF3,
            0x7A, // JSR Print_Str_d
            0x20,
            0xEF, // BRA loop (-17)
            0x12, // pad
        ]);
        assert_eq!(rom.len() as u16, msg_addr);
        rom.extend_from_slice(b"HELLO\x80");
        rom.resize(4096, 0xFF);

        let mut console = Console::from_bytes(&rom, Settings::default()).unwrap();
        console.run_frame(Input::default());
        console.run_frame(Input::default());

        let lit = console.intensity_buffer().iter().filter(|&&v| v > 0).count();
        assert!(lit > 40, "expected rasterized EXEC text pixels, got {lit}");
    }

    #[test]
    fn add_score_and_compare_score_handle_carry_and_leading_zeros() {
        let mut console = Console::from_bytes(&[0u8; 4096], Settings::default()).unwrap();
        clear_score(&mut console, 0xC900);
        add_score(&mut console, 0xC900, bcd_to_u32(0x0125));
        add_score(&mut console, 0xC900, bcd_to_u32(0x0900));
        let got: [u8; 7] = std::array::from_fn(|i| read_ram(&console, 0xC900 + i as u16));
        assert_eq!(&got, b"  1025\x80");

        clear_score(&mut console, 0xC910);
        add_score(&mut console, 0xC910, bcd_to_u32(0x0500));
        assert_eq!(compare_score(&console, 0xC900, 0xC910), 1);
        assert_eq!(compare_score(&console, 0xC910, 0xC900), 2);
        assert_eq!(compare_score(&console, 0xC900, 0xC900), 0);
    }
}
