# Status

What works today, and what does not. [Roadmap](../ROADMAP.md) says what comes next. What games do
on vexemu belongs in its compatibility database on emuforge.org, and never here.

## The console

| Subsystem | State | Notes |
|---|---|---|
| MC68A09 CPU | planned | Next milestone |
| MOS 6522 VIA & memory bus | planned | |
| Analog vector display & phosphor CRT | planned | |
| GI AY-3-8912 PSG & controllers | planned | Will reuse `forge-ym2149` (`Chip::Ay38910`) |
| Built-in EXEC BIOS replacement | planned | Clean-room implementation of `$F000–$FFFF` |
| Cartridges (32 KB & PB6 64 KB) | planned | |
| Savestates (`forge-state`) | planned | |

## The app

None of `apps/vexemu`, `extras/overlays`, `apps/vexemu-libretro`, `apps/vexemu-wasm`,
`apps/vexemu-lab`, or `apps/vexemu-dev` exist yet.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1 to 9 | everything: scaffold only, no emulator code yet |

## Known gaps and guesses

None yet — emulator implementation begins after the initial scaffold commit.
