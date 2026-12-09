# Built-in EXEC BIOS Replacement (`$E000–$FFFF`)

The GCE Vectrex ships with an 8 KiB built-in ROM (`$E000–$FFFF`) containing the **Executive
(EXEC)** BIOS (`$F000–$FFFF`) and the built-in game *Mine Storm* (`$E000–$EFFF`). Per emuforge
Commandment 3, vexemu requires no proprietary BIOS file: our open-source replacement in
`crates/vexemu-core/src/exec.rs` provides the public EXEC interface from scratch and omits the
copyrighted *Mine Storm* game (displaying a minimal `VEXEMU / NO CARTRIDGE` screen if started
without a valid GCE cartridge header).

## Sources and clean-room boundary

- **Used:** Public GCE Vectrex Programmer's Manual routine specifications, system RAM variable map
  (`$C800–$C87F`), chip data sheets (MC6809, 6522 VIA, AY-3-8912), black-box cartridge call
  observations, and developer-only boundary watching via `vexemu-dev --features firmware`
  (`forge-firmware`).
- **Never used:** Disassemblies, listings, or raw bytes of GCE's EXEC ROM or *Mine Storm*, nor
  other Vectrex emulators' source code.
- **Data tables in `$E000–$FFFF`:**
  - `$FC6D` / `$FC7D`: Quarter-wave sine and cosine magnitudes generated from `sin(i * pi / 32) * 127`.
  - `$FC8D`: 64-entry 12-TET equal-temperament AY-3-8912 period table (`round(1_500_000 / (16 * f))`).
  - `$FE00` / `$FEB6` and `$FD0D`–`$FF62`: Original open-source ADSR envelope, flat twang table,
    and brief fanfare headers at public documented music addresses.
  - Raster text (`Print_Str`): Rendered through VIA Shift Register Mode 6 using an original
    clean-room 5×7 uppercase ASCII bitmap font (`FONT_5X7`).

## Implemented EXEC entry points

- **Boot and timing:** `Cold_Start` (`$F000`), `Warm_Start` (`$F06C`), `Init_VIA` (`$F14C`),
  `Init_OS_RAM` (`$F164`), `Init_OS` (`$F18B`), `Wait_Recal` (`$F192`), `Set_Refresh` (`$F1A2`),
  `DP_to_D0` (`$F1AA`), `DP_to_C8` (`$F1AF`), `Delay_*` (`$F56D`–`$F57D`).
- **Input:** `Read_Btns_Mask` (`$F1B4`), `Read_Btns` (`$F1BA`), `Joy_Analog` (`$F1F5`),
  `Joy_Digital` (`$F1F8`).
- **Sound and music:** `Sound_Byte*` (`$F256`/`$F259`/`$F25B`), `Clear_Sound` (`$F272`),
  `Sound_Bytes*` (`$F27D`/`$F284`), `Do_Sound*` (`$F289`/`$F28C`), `Init_Music_Buf` (`$F533`),
  `Init_Music_chk`/`Init_Music`/`Init_Music_dft` (`$F687`/`$F68D`/`$F692`), `Explosion_Snd`
  (`$F92E`).
- **Beam intensity, zeroing, moves, and dots:** `Intensity_*` (`$F29D`–`$F2AB`), `Dot_*`
  (`$F2BE`–`$F2DE`), `Recalibrate` (`$F2E6`), `Moveto_*` (`$F2F2`–`$F312`), `Reset0*` /
  `Check0Ref` / `Reset_Pen` (`$F34A`–`$F36B`).
- **Vector drawing and raster text:** `Print_Str_*` / `Print_List*` / `Print_Ships*`
  (`$F373`–`$F393`, `$F495`), `Mov_Draw_VL*` (`$F3AD`–`$F3BE`), `Draw_VL*` / `Draw_Line_d`
  (`$F3CE`–`$F3DF`), `Draw_VLp*` (`$F404`–`$F410`), `Draw_Pat_VL*` (`$F433`–`$F439`),
  `Draw_VL_mode` (`$F46E`).
- **Math, PRNG, rotation, scoring, and collision:** `Random*` (`$F511`/`$F517`), `Clear_x_*`
  (`$F53F`–`$F552`), `Dec_*Counters` (`$F55A`/`$F563`), `Bitmask_a` (`$F57E`), `Abs_*`
  (`$F584`/`$F58B`), `Rise_Run_*` / `Get_Rise_*` (`$F593`–`$F603`), `Rot_VL*` (`$F610`–`$F62B`),
  `Move_Mem_*` (`$F67F`/`$F683`), `Select_Game` (`$F7A9`), `Clear_Score` / `Add_Score_*` /
  `Strip_Zeros` / `Compare_Score` / `New_High_Score` (`$F84F`–`$F8D8`), `Obj_Hit*` (`$F8E5`–`$F8FF`).

## Known gaps and boundary findings

- Initial clean-room implementation covers the documented public entry points above; routine
  differences observed on real cartridges via `vexemu-dev --features firmware` will be recorded
  here as each fix lands.
