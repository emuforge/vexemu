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

The following findings were observed at the boundary across 31 retail cartridges using
`vexemu-dev compare <rom> --firmware <developer-dump> --frames 1100` (`forge-firmware`) and
`forge/tools/firmware.py`, with both RAM and VIA/beam state (`ORB`, `ORA`, `T1L`, `PCR`, `Y_sh`,
`Z_sh`, beam `x`/`y`) compared, and fixed in `crates/vexemu-core/src/exec.rs`:

- **`Check0Ref` (`$F34F`) after vector lists, and `Reset0Ref` (`$F354`) / `Intensity_*` `ORB`:**
  Observed across *Armor Attack* (`$F437` `Draw_Pat_VL`), *Bedlam* (`$F40E`, `$F3DF`), *Pole
  Position* (`$F3D8`), *Blitz!* (`$F495`), and *WebWars* (`$F354`, `$F2A5`, `$F2AB`): every
  `Mov_Draw_VL*`, `Draw_VL*`, `Draw_Line_d` (which also advances `X += 2`), `Draw_VLp*`,
  `Draw_Pat_VL*`, and `Draw_VL_mode` routine ends with `Check0Ref`, `Dot_List` (`$F2D5`) and
  `Print_Str` (`$F495`) end with unconditional `Reset0Ref`, while single-dot calls
  (`$F2BE`–`$F2C5`) do not zero the beam. `Reset0Ref` and `Intensity_*` must restore `ORB = $01`
  (MUX off, `SEL = 0`) because cartridges like *WebWars* use `DEC <$00` / `INC <$00` to latch `Y`,
  and `Reset0Ref` zeros offset (`SEL = 1`) without overwriting `y_sh`. `Warm_Start` leaves
  `Vec_0Ref_Enable` (`$C824`) at `0` from `Init_OS_RAM`; `Wait_Recal` (`$F192`) and `Recalibrate`
  (`$F2E6`) leave `T1L_lo = $FF`.
- **`Read_Btns_Mask` (`$F1B4`), `Read_Btns` (`$F1BA`), and `Joy_Digital` (`$F1F8`):** Observed in
  *Armor Attack* (frames 842, 850, 870), *HyperChase* (`$C815 = $08`), *Cosmic Chasm*, and
  *WebWars*: bit `1` in `A` masks held buttons to rising edges (`raw & !(prev & mask)`);
  `Vec_Button_1_1..2_4` (`$C812–$C819`) store the masked bit value (`1 << bit`, not `1`);
  `Joy_Digital` writes `+$40` / `-$40` (`$C0`) / `0` to `$C81B–$C81E`.
- **Trig, rotation, and transform (`$F5D9`–`$F663`):** Observed across *Armor Attack*, *Bedlam*,
  *3D Crazy Coaster*, *Polar Rescue*, *Rip Off*, *Space Wars*, *Star Castle*, and *WebWars*:
  `Vec_Run_Index` (`$C837–$C838` = sin) and `Vec_Rise_Index` (`$C839–$C83A` = cos) use 256-scaled
  `(mag, flags)` encoding (`flags` bit 7 = sign, bit 0 = `1.0` overflow), eliminating off-by-1
  rotation shrinkage at 0°/90°/180°/270°. `Vec_RiseRun_Tmp` is `$C83C`, and `Xform_Run*`/
  `Xform_Rise*` complement `flags` into `B` and `$C83C` when the input byte is negative.
  `Rot_VL_Mode` (`$F62B`, *3D Crazy Coaster*) and `Rot_VL_dft` (`$F637`, *Bedlam*) are mid-routine
  entry points after `PSHS DP` and pop saved `DP` before `RTS`.
- **`Select_Game` (`$F7A9`), `Print_Str` (`$F495`), and score/collision (`$F84F`–`$F8FF`):**
  `Select_Game` runs an interactive per-frame `PLAYER N / GAME M` menu until Button 4 (Start) and
  returns with `DP = $C8` (required by *HyperChase* and *Berzerk*). `Print_Str` stores the start
  pointer `U` in `Vec_Str_Ptr` (`$C82C–$C82D`). `Clear_Score` (`$F84F`, *StarHawk*/*3D Mine Storm*)
  leaves `A = '0' ($30), B = $80`; `Add_Score_a`/`Add_Score_d` (`$F85E`/`$F87C`) take BCD digits
  and do not overwrite `X + 6`; `Obj_Hit` (`$F8FF`, *StarHawk*) sets `Z` when `x1 == x2` on a hit.
- **Memory, counters, music, and explosion RAM (`$F164`, `$F53F`–`$F563`, `$F683`, `$F687`, `$F92E`):**
  `Init_OS_RAM` (`$F164`, *Space Wars*/*Pole Position*) clears `$C800–$C87A` and increments `$C87D`
  rather than overwriting the seed; `Clear_x_b_a` (`$F552`) fills `B + 1` bytes; `Clear_x_b`/
  `Clear_x_d` leave `A = $FF, B = $FF`; `Move_Mem_a` (`$F683`) leaves `A = $FF`; `Dec_Counters`
  (`$F563`) decrements `B + 1` counters at `X`; music pointers live at `$C84F–$C852` and explosion
  parameters at `Vec_Expl_1..4` (`$C858–$C85B`, avoiding game RAM at `$C868+` in *Star Castle*).
- **Remaining open items:** *Fortress of Narzod* calls internal helpers in the omitted `$E000–$EFFF`
  *Mine Storm* area (`$E7D2–$EAF0`); `Init_Music_chk` (`$F687`), `Explosion_Snd` (`$F92E`), and
  `Random` (`$F517`) use clean-room approximations whose internal RAM state still differs in detail;
  3D Imager titles await 3D Imager shutter-wheel support.
